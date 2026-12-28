// The Info pane's "Frame rate" and "Video format" rows (phase 5, 1.x 1.28's rows): worked out on a thread of their
// own (a Media Foundation reader for files that aren't MP4/MOV inside takes tens of ms) and kept per file; the window
// hears about a finished one through WM_APP_SYSTEM 10 and fills its rows again. Switching never waits for this.
use crate::mp4;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Clone, Debug, Default)]
pub struct Facts {
    /// "H.264", "HEVC", "VP9"... ("" = not known)
    pub format: String,
    /// From the file's own frame times (MP4/MOV): None = use the player's rate.
    pub rate: Option<mp4::Rate>,
}

/// Per file: its size and date when asked (a replaced file is worked out again) and the facts (None = on their way).
type Entry = (Option<(u64, std::time::SystemTime)>, Option<Facts>);
static CACHE: Mutex<Option<HashMap<PathBuf, Entry>>> = Mutex::new(None);
/// One worker at a time; only the newest file asked waits for it (phase 5 review: a thread per file started dozens
/// of readers when Right was held with the Info pane open).
static NEXT: Mutex<Option<(PathBuf, isize)>> = Mutex::new(None);
static RUNNING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// The worker that counts, and since when it works on its file (READINESS S2: a file that never answers, on a dead
/// network share, held Info up for every later video until restart). After LIMIT_S on one file it is let go: a new
/// worker takes the newer files; the old one ends unseen when (if) its file answers.
static GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static BUSY_SINCE: Mutex<Option<std::time::Instant>> = Mutex::new(None);
const LIMIT_S: u64 = 8;

fn stamp(p: &Path) -> Option<(u64, std::time::SystemTime)> {
    std::fs::metadata(p).ok().and_then(|m| Some((m.len(), m.modified().ok()?)))
}

/// The facts if they are known (None = not yet, or asked and on their way).
pub fn get(p: &Path) -> Option<Facts> {
    CACHE.lock().unwrap().as_ref().and_then(|m| m.get(p).cloned()).and_then(|(_, f)| f)
}

/// Works the facts out on the worker unless known or on their way; posts WM_APP_SYSTEM 10 to `hwnd` when done.
pub fn ask(p: &Path, hwnd: isize) {
    {
        let mut g = CACHE.lock().unwrap();
        let m = g.get_or_insert_with(HashMap::new);
        if let Some((st, f)) = m.get(p) {
            // on their way, or known for this very file
            if f.is_none() || *st == stamp(p) {
                return;
            }
        }
    }
    *NEXT.lock().unwrap() = Some((p.to_path_buf(), hwnd));
    if RUNNING.swap(true, std::sync::atomic::Ordering::SeqCst) {
        let stuck = BUSY_SINCE.lock().unwrap().is_some_and(|t| t.elapsed().as_secs() >= LIMIT_S);
        if !stuck || crate::util::flag("--vinfo-old") {
            return;
        }
        crate::util::log("video facts: the worker is stuck on a file; a new one takes over");
    }
    let me = GEN.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
    *BUSY_SINCE.lock().unwrap() = None;
    let _ = std::thread::Builder::new().name("video facts".into()).spawn(move || {
        let mine = || GEN.load(std::sync::atomic::Ordering::SeqCst) == me;
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        }
        crate::mf::startup();
        loop {
            if !mine() {
                break; // let go of while stuck: the newer worker has the queue
            }
            let job = NEXT.lock().unwrap().take();
            let Some((p, hwnd)) = job else {
                RUNNING.store(false, std::sync::atomic::Ordering::SeqCst);
                // (asked again between the look and the stop: carry on, unless another worker took it)
                if NEXT.lock().unwrap().is_some() && !RUNNING.swap(true, std::sync::atomic::Ordering::SeqCst) {
                    continue;
                }
                break;
            };
            let st = stamp(&p);
            {
                let mut g = CACHE.lock().unwrap();
                let m = g.get_or_insert_with(HashMap::new);
                if m.len() > 256 {
                    m.clear();
                }
                m.insert(p.clone(), (st, None));
            }
            *BUSY_SINCE.lock().unwrap() = Some(std::time::Instant::now());
            let f = work_out(&p);
            if mine() {
                *BUSY_SINCE.lock().unwrap() = None;
            }
            if let Some(m) = CACHE.lock().unwrap().as_mut() {
                m.insert(p, (st, Some(f)));
            }
            crate::system::post_to(hwnd, 10);
        }
    });
}

fn work_out(p: &Path) -> Facts {
    // tests: a file that never answers (a dead network share)
    if crate::util::arg("--vinfo-hang").is_some_and(|n| p.to_string_lossy().contains(n.as_str())) {
        std::thread::sleep(std::time::Duration::from_secs(600));
    }
    if let Some(v) = mp4::tracks(p).into_iter().find(|t| t.is_video()) {
        let format = match &v.codec {
            b"avc1" | b"avc3" => "H.264".to_string(),
            b"hvc1" | b"hev1" => "HEVC".to_string(),
            b"dvh1" | b"dvhe" => "HEVC (Dolby Vision)".to_string(),
            b"dva1" | b"dvav" => "H.264 (Dolby Vision)".to_string(),
            b"av01" => "AV1".to_string(),
            b"vp09" => "VP9".to_string(),
            b"vp08" => "VP8".to_string(),
            b"mp4v" => "MPEG-4".to_string(),
            b"ap4h" | b"ap4x" | b"apch" | b"apcn" | b"apcs" | b"apco" => "ProRes".to_string(),
            b"jpeg" | b"mjpa" | b"mjpb" => "Motion JPEG".to_string(),
            c => String::from_utf8_lossy(c).trim().to_string(),
        };
        return Facts { format, rate: (v.rate.usual > 0.0).then_some(v.rate) };
    }
    Facts { format: crate::mf::video_format(p).unwrap_or_default(), rate: None }
}

/// A rate as people know it: 29.97, 30, 23.976 (within 0.5% of a usual one), else one decimal ("95.5"), no ".0".
pub fn rate_number(r: f64) -> String {
    const USUAL: [f64; 18] = [23.976, 24.0, 25.0, 29.97, 30.0, 48.0, 50.0, 59.94, 60.0, 72.0, 90.0, 100.0, 119.88, 120.0, 144.0, 165.0, 240.0, 300.0];
    // the nearest of them, not the first (23 Dec 2026: exact 60 fps showed 59.94, 30 showed 29.97; `--rate-old`)
    let near = |u: &f64| (r - u).abs() <= u * 0.005;
    let r = if crate::util::flag("--rate-old") { USUAL.iter().copied().find(near) } else { USUAL.iter().copied().filter(near).min_by(|a, b| (r - a).abs().total_cmp(&(r - b).abs())) }.unwrap_or(r);
    if (r - r.round()).abs() < 0.001 {
        format!("{:.0}", r)
    } else if USUAL.contains(&r) {
        let s = format!("{:.3}", r);
        s.trim_end_matches('0').to_string()
    } else {
        format!("{:.1}", r)
    }
}

/// The rate's number for the line of facts under the picture: the same number Info's Frame rate row shows
/// (20 Dec 2026: the line rounded to whole frames, "60 fps", beside Info's "59.94 fps"). `old` = as it was.
pub fn rate_short(f: Option<&Facts>, player_fps: f64, old: bool) -> String {
    if old {
        return format!("{:.0}", player_fps);
    }
    match f.and_then(|f| f.rate.clone()) {
        Some(r) if r.variable && (r.usual - r.avg).abs() > 2.0 => rate_number(r.avg),
        Some(r) => rate_number(r.usual),
        None => rate_number(player_fps),
    }
}

/// The Frame rate row: "30 fps", or "about 95.5 fps (up to 120)" when the frame times vary and the usual rate is
/// more than 2 off the average (1.x's rule); `player_fps` for files without their own frame times.
pub fn rate_text(f: Option<&Facts>, player_fps: f64) -> Option<String> {
    match f.and_then(|f| f.rate.clone()) {
        Some(r) if r.variable && (r.usual - r.avg).abs() > 2.0 => Some(fvlang::tf("info.rateVaries", &[("avg", &rate_number(r.avg)), ("max", &rate_number(r.max.max(r.usual)))]).to_string()),
        Some(r) => Some(fvlang::tf("info.rateFps", &[("fps", &rate_number(r.usual))]).to_string()),
        None if player_fps > 0.0 => Some(fvlang::tf("info.rateFps", &[("fps", &rate_number(player_fps))]).to_string()),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The line under the picture and Info's Frame rate row show the same number.
    #[test]
    fn the_line_and_info_show_the_same_rate() {
        for (fps, says) in [(60.0, "60"), (60000.0 / 1001.0, "59.94"), (30.0, "30"), (30000.0 / 1001.0, "29.97"), (24.0, "24"), (24000.0 / 1001.0, "23.976"), (120.0, "120"), (120000.0 / 1001.0, "119.88"), (25.0, "25")] {
            assert_eq!(rate_number(fps), says);
        }
        for fps in [59.94, 60000.0 / 1001.0, 29.97, 23.976, 30.0, 60.0, 25.0, 95.5] {
            let info = rate_text(None, fps).unwrap();
            let line = rate_short(None, fps, false);
            assert!(info.starts_with(&format!("{line} ")) || info.contains(&format!(" {line} ")), "{fps}: line {line}, Info {info}");
        }
        assert_eq!(rate_short(None, 59.94, false), "59.94");
        // the control: as it was, "60" beside Info's "59.94 fps"
        assert_eq!(rate_short(None, 59.94, true), "60");
        assert!(!rate_text(None, 59.94).unwrap().contains("60"));
    }
}
