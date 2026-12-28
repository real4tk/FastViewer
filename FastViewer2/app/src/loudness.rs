// Even out volume (1.29's Loudness.cs): each file's loudness by ITU BS.1770 (K-weighting, 400 ms blocks every 100 ms,
// gates at -70 LUFS and -10 LU), measured in the background from the same heard sound the player plays; the file then
// plays turned to -18 LUFS (cut at most 15 dB, boost at most 6 dB, less boost for files close to silence, never past
// -1 dBFS). Phase 5: kept in 1.x's own %LOCALAPPDATA%\FastViewer\loudness.txt, 1.x's key and number format
// (fvmigrate::loudness); tests with `--loudness <file>` keep 2.0's old "lufs|peak|seconds|key" lines.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Condvar, Mutex};

const TARGET: f64 = -18.0;
const MAX_CUT: f64 = 15.0;
const MAX_BOOST: f64 = 6.0;

#[derive(Clone, Copy, Debug)]
pub struct Measured {
    pub lufs: f64,
    /// Highest sample (0..1).
    pub peak: f64,
    /// Seconds that passed the gates.
    pub secs: f64,
}

/// The gain a file plays at (1 = as it is).
pub fn gain_of(m: &Measured) -> f32 {
    if !m.lufs.is_finite() || m.lufs < -70.0 || m.secs < 1.0 {
        return 1.0;
    }
    let boost = if m.lufs >= -30.0 { MAX_BOOST } else if m.lufs <= -40.0 { 0.0 } else { MAX_BOOST * (m.lufs + 40.0) / 10.0 };
    let mut db = (TARGET - m.lufs).clamp(-MAX_CUT, boost);
    if db > 0.0 && m.peak > 0.0 {
        db = db.min(20.0 * (0.89 / m.peak).log10()).max(0.0);
    }
    10f64.powf(db / 20.0) as f32
}

fn key(p: &Path) -> String {
    let m = std::fs::metadata(p).ok();
    let size = m.as_ref().map(|m| m.len()).unwrap_or(0);
    let t = m.and_then(|m| m.modified().ok()).and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis()).unwrap_or(0);
    format!("{}|{}|{}", p.display(), size, t).to_lowercase()
}

struct Store {
    known: Option<HashMap<String, Measured>>,
    file: Option<PathBuf>,
}

static STORE: Mutex<Store> = Mutex::new(Store { known: None, file: None });
static QUEUE: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());
static WAKE: Condvar = Condvar::new();
static STARTED: std::sync::Once = std::sync::Once::new();
type Callback = Box<dyn Fn() + Send + Sync>;
static CALLBACKS: Mutex<Vec<(PathBuf, Callback)>> = Mutex::new(Vec::new());

fn with<R>(f: impl FnOnce(&mut HashMap<String, Measured>, &Option<PathBuf>) -> R) -> R {
    let mut s = STORE.lock().unwrap();
    if s.known.is_none() {
        s.file = match crate::util::arg("--loudness") {
            Some(f) => Some(PathBuf::from(f)),
            None if crate::util::arg("--test").is_some() => None,
            None => std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("FastViewer2").join("loudness.txt")),
        };
        let mut m = HashMap::new();
        if let Some(f) = &s.file {
            if let Ok(t) = std::fs::read_to_string(f) {
                for l in t.lines() {
                    let p: Vec<&str> = l.splitn(4, '|').collect();
                    if p.len() == 4 {
                        if let (Ok(a), Ok(b), Ok(c)) = (p[0].parse(), p[1].parse(), p[2].parse()) {
                            m.insert(p[3].to_string(), Measured { lufs: a, peak: b, secs: c });
                        }
                    }
                }
            }
        }
        s.known = Some(m);
    }
    let file = s.file.clone();
    f(s.known.as_mut().unwrap(), &file)
}

/// 1.x's loudness store (the real file; None in tests, which use their own `--loudness` file or memory).
static SHARED: Mutex<Option<Option<fvmigrate::loudness::Store>>> = Mutex::new(None);

fn with_shared<R>(f: impl FnOnce(&mut fvmigrate::loudness::Store) -> R) -> Option<R> {
    let mut g = SHARED.lock().unwrap();
    let s = g.get_or_insert_with(|| {
        if crate::util::arg("--loudness").is_some() || crate::util::arg("--test").is_some() {
            None
        } else {
            Some(fvmigrate::loudness::Store::new(fvmigrate::loudness::file()))
        }
    });
    s.as_mut().map(f)
}

/// The measured loudness of `p`, if known.
pub fn known(p: &Path) -> Option<Measured> {
    // (asks the disk before the list is locked: a dead network folder held up every other file's: second code review, R2)
    let sk = fvmigrate::loudness::key_of(&p.to_string_lossy());
    if let Some(r) = with_shared(|st| sk.as_ref().and_then(|k| st.get_key(k))) {
        return r.map(|m| Measured { lufs: m.lufs as f64, peak: m.peak as f64, secs: m.secs as f64 });
    }
    let k = key(p);
    with(|m, _| m.get(&k).copied())
}

/// Asks for `p` to be measured (first in line); `done` is called on the measuring thread when it is.
pub fn want(p: &Path, done: impl Fn() + Send + Sync + 'static) {
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new().name("loudness".into()).spawn(worker);
    });
    CALLBACKS.lock().unwrap().push((p.to_path_buf(), Box::new(done)));
    let mut q = QUEUE.lock().unwrap();
    q.retain(|x| x != p);
    q.insert(0, p.to_path_buf());
    WAKE.notify_one();
}

/// Asks for `p` to be measured when nothing more urgent waits (the neighbours of the file on screen, 1.x: measured
/// ahead, 0.6 s after the last switch).
pub fn want_later(p: &Path) {
    if known(p).is_some() {
        return;
    }
    STARTED.call_once(|| {
        let _ = std::thread::Builder::new().name("loudness".into()).spawn(worker);
    });
    let mut q = QUEUE.lock().unwrap();
    if !q.iter().any(|x| x == p) {
        q.push(p.to_path_buf());
    }
    WAKE.notify_one();
}

fn worker() {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        // background mode: lowest processor, disk and memory priority
        let _ = windows::Win32::System::Threading::SetThreadPriority(windows::Win32::System::Threading::GetCurrentThread(), windows::Win32::System::Threading::THREAD_MODE_BACKGROUND_BEGIN);
    }
    crate::mf::startup();
    loop {
        let p = {
            let mut q = QUEUE.lock().unwrap();
            while q.is_empty() {
                q = WAKE.wait(q).unwrap();
            }
            q.remove(0)
        };
        if known(&p).is_none() {
            let t0 = std::time::Instant::now();
            if let Some(m) = measure(&p) {
                crate::util::log(&format!("loudness: {} {:.1} LUFS, peak {:.3}, {:.1} s counted, plays at {:.2}x ({:.0} ms)", crate::files::name(&p), m.lufs, m.peak, m.secs, gain_of(&m), t0.elapsed().as_secs_f64() * 1000.0));
                let k = key(&p);
                let sk = fvmigrate::loudness::key_of(&p.to_string_lossy());
                let shared = with_shared(|st| st.put_key(sk.as_ref().unwrap_or(&k), &fvmigrate::loudness::Measured { lufs: m.lufs as _, peak: m.peak as _, secs: m.secs as _ }));
                if let Some(Err(e)) = &shared {
                    crate::util::log(&format!("loudness: couldn't keep it: {e}"));
                }
                if shared.is_none() { with(|map, file| {
                    map.insert(k.clone(), m);
                    if let Some(f) = file {
                        if let Some(d) = f.parent() {
                            let _ = std::fs::create_dir_all(d);
                        }
                        let line = format!("{}|{}|{}|{}\r\n", m.lufs, m.peak, m.secs, k);
                        let big = std::fs::metadata(f).map(|x| x.len() > 600_000).unwrap_or(false);
                        if big {
                            let _ = std::fs::write(f, line);
                        } else {
                            use std::io::Write;
                            if let Ok(mut fh) = std::fs::OpenOptions::new().create(true).append(true).open(f) {
                                let _ = fh.write_all(line.as_bytes());
                            }
                        }
                    }
                }); }
            }
        }
        let cbs: Vec<(PathBuf, Callback)> = {
            let mut c = CALLBACKS.lock().unwrap();
            let all: Vec<(PathBuf, Callback)> = c.drain(..).collect();
            let (mine, rest): (Vec<_>, Vec<_>) = all.into_iter().partition(|(x, _)| *x == p);
            *c = rest;
            mine
        };
        for (_, f) in cbs {
            f();
        }
    }
}

/// BS.1770 integrated loudness of the heard sound.
pub fn measure(p: &Path) -> Option<Measured> {
    // K-weighting at 48 kHz: a high shelf, then a high pass (each channel)
    let (sb, sa) = ([1.53512485958697, -2.69169618940638, 1.19839281085285], [-1.69065929318241, 0.73248077421585]);
    let (hb, ha) = ([1.0, -2.0, 1.0], [-1.99004745483398, 0.99007225036621]);
    let mut st = [[0f64; 4]; 2];
    let mut ht = [[0f64; 4]; 2];
    let mut sums: Vec<f64> = Vec::new(); // 100 ms mean squares, channels added
    let mut acc = 0.0f64;
    let mut n = 0usize;
    let mut peak = 0.0f64;
    let ok = crate::sound::decode_heard(p, |frames| {
        for f in frames.chunks_exact(2) {
            let mut e = 0.0;
            for ch in 0..2 {
                let x = f[ch] as f64;
                peak = peak.max(x.abs());
                let s = &mut st[ch];
                let y = sb[0] * x + sb[1] * s[0] + sb[2] * s[1] - sa[0] * s[2] - sa[1] * s[3];
                s[1] = s[0];
                s[0] = x;
                s[3] = s[2];
                s[2] = y;
                let h = &mut ht[ch];
                let y2 = hb[0] * y + hb[1] * h[0] + hb[2] * h[1] - ha[0] * h[2] - ha[1] * h[3];
                h[1] = h[0];
                h[0] = y;
                h[3] = h[2];
                h[2] = y2;
                e += y2 * y2;
            }
            acc += e;
            n += 1;
            if n == 4800 {
                sums.push(acc / 4800.0);
                acc = 0.0;
                n = 0;
            }
        }
        true
    });
    if !ok {
        return None;
    }
    let blocks: Vec<f64> = sums.windows(4).map(|w| w.iter().sum::<f64>() / 4.0).collect();
    let l = |ms: f64| -0.691 + 10.0 * ms.max(1e-12).log10();
    let abs: Vec<f64> = blocks.iter().copied().filter(|&b| l(b) > -70.0).collect();
    if abs.is_empty() {
        return Some(Measured { lufs: f64::NEG_INFINITY, peak, secs: 0.0 });
    }
    let rel = l(abs.iter().sum::<f64>() / abs.len() as f64) - 10.0;
    let gated: Vec<f64> = abs.iter().copied().filter(|&b| l(b) > rel).collect();
    let lufs = l(gated.iter().sum::<f64>() / gated.len().max(1) as f64);
    Some(Measured { lufs, peak, secs: gated.len() as f64 * 0.1 })
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
// RUN ALONE, up to ~60 s. It asks Windows for a share on 192.0.2.1 (reserved for examples, nobody answers):
// the only test here that leaves the PC. LOCALAPPDATA points to a scratch folder, so 1.x's real list isn't opened.
// =====================================================================================================
#[cfg(test)]
mod s6_tests {
    use super::*;
    use std::time::{Duration, Instant};

    #[test]
    fn s6_r2_local_file_waits() {
        let d = std::env::temp_dir().join("fv-review2").join(format!("loud-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        unsafe { std::env::set_var("LOCALAPPDATA", &d) };
        let local = d.join("a.mp4");
        std::fs::write(&local, b"x").unwrap();
        let _ = known(&local); // (the list is made)
        let dead = std::thread::spawn(|| {
            let t0 = Instant::now();
            let _ = known(Path::new(r"\\192.0.2.1\none\b.mp4"));
            t0.elapsed()
        });
        std::thread::sleep(Duration::from_millis(300));
        let t0 = Instant::now();
        let _ = known(&local);
        let waited = t0.elapsed();
        let dead = dead.join().unwrap();
        println!("dead share: {dead:?}; the local file waited {waited:?}");
        if dead < Duration::from_secs(1) {
            println!("Windows answered at once: nothing tested");
            return;
        }
        assert!(waited < Duration::from_millis(200), "a local file waited {waited:?} for the dead share");
    }
}
