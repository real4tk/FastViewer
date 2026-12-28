// FastViewer2-health connected (phase 4d; built ahead in ..\..\FastViewer2-health, see its HANDOFF.md).
// `--health off` switches the log off for a run (the measuring compares on and off with the same exe);
// `--health-file <path>` writes to a scratch file (test runs never touch the real log: without it a test run has the log
// off); `--health-time` times every recording call on the switching path and logs the total at exit.
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::OnceLock;

use crate::files::Media;
use crate::util;

static FIRST: AtomicBool = AtomicBool::new(true);
/// Launched with a file: the first file shown is the cold start (without one, the first is opened later from the
/// welcome screen and the time since launch would include however long it sat there).
static COLD: AtomicBool = AtomicBool::new(false);
/// A file handed over by a second FastViewer (opened from Explorer while running): the next one shown is an "open".
static OPEN_NEXT: AtomicBool = AtomicBool::new(false);
static TIME: OnceLock<bool> = OnceLock::new();
static CALLS: AtomicU64 = AtomicU64::new(0);
static NANOS: AtomicU64 = AtomicU64::new(0);
static WORST: AtomicU64 = AtomicU64::new(0);
static EACH: std::sync::Mutex<Vec<u64>> = std::sync::Mutex::new(Vec::new());
/// The run's `--health off`: the setting can't switch it back on.
static FORCED_OFF: AtomicBool = AtomicBool::new(false);

pub fn start(test: bool, with_file: bool) {
    COLD.store(with_file, Ordering::Relaxed);
    let mut cfg = fvhealth::Config::new(crate::system::VERSION);
    let file = util::arg("--health-file");
    if let Some(p) = &file {
        cfg.path = p.into();
    }
    let off = util::arg("--health").as_deref() == Some("off") || (test && file.is_none());
    FORCED_OFF.store(off, Ordering::Relaxed);
    // nothing is recorded until the first window has read Settings (app.rs) and switched it on: the setting holds
    // from the very first moment. The writer thread starts now and waits.
    cfg.enabled = false;
    fvhealth::start(cfg);
    util::log(&format!("health: writer ready ({}){}", fvhealth::path().map(|p| p.display().to_string()).unwrap_or_default(), if off { ", log off for this run" } else { "" }));
}

pub fn set_enabled(on: bool) {
    let on = on && !FORCED_OFF.load(Ordering::Relaxed);
    if on != fvhealth::enabled() {
        util::log(&format!("health: log {}", if on { "on" } else { "off" }));
    }
    fvhealth::set_enabled(on);
}

/// viewer.rs WM_APP_OPEN: the next file shown was opened from outside (Explorer) into this running FastViewer.
pub fn opened_from_outside() {
    OPEN_NEXT.store(true, Ordering::Relaxed);
}

/// A file came on screen `ms` after it was asked for (viewer.rs `put`). The first one of the process is the cold start.
#[inline]
pub fn shown(media: Option<Media>, ms: f64) {
    let kind = match media {
        Some(Media::Video) => fvhealth::Kind::Video,
        Some(Media::Music) => fvhealth::Kind::Song,
        _ => fvhealth::Kind::Photo,
    };
    let timed = *TIME.get_or_init(|| util::flag("--health-time"));
    let t0 = timed.then(std::time::Instant::now);
    let first = FIRST.swap(false, Ordering::Relaxed);
    if first && COLD.load(Ordering::Relaxed) {
        fvhealth::shown(kind, fvhealth::How::Cold, util::since_start_ms());
    } else if OPEN_NEXT.swap(false, Ordering::Relaxed) {
        fvhealth::shown(kind, fvhealth::How::Open, ms);
    } else {
        fvhealth::shown(kind, fvhealth::How::Switch, ms);
    }
    if let Some(t0) = t0 {
        let ns = t0.elapsed().as_nanos() as u64;
        CALLS.fetch_add(1, Ordering::Relaxed);
        NANOS.fetch_add(ns, Ordering::Relaxed);
        WORST.fetch_max(ns, Ordering::Relaxed);
        EACH.lock().unwrap().push(ns);
    }
}

pub fn stop() {
    let n = CALLS.load(Ordering::Relaxed);
    if n > 0 {
        let mut e = EACH.lock().unwrap().clone();
        e.sort();
        util::log(&format!("health: recording call: median {} ns, 90% within {} ns, slowest {} ns (first call {} ns)", e[e.len() / 2], e[e.len() * 9 / 10], e[e.len() - 1], EACH.lock().unwrap()[0]));
        util::log(&format!(
            "health: {n} recording calls on the switching path, {:.1} us in all, {:.0} ns each on average, slowest {:.1} us (log {})",
            NANOS.load(Ordering::Relaxed) as f64 / 1000.0,
            NANOS.load(Ordering::Relaxed) as f64 / n as f64,
            WORST.load(Ordering::Relaxed) as f64 / 1000.0,
            if fvhealth::enabled() { "on" } else { "off" }
        ));
    }
    let t0 = std::time::Instant::now();
    fvhealth::shutdown();
    let (writes, last, cycles) = fvhealth::writer_info();
    util::log(&format!("health: final write {:.1} ms; {writes} writes in this run (last {} bytes), writer thread {:.2} M cycles", t0.elapsed().as_secs_f64() * 1000.0, last.map(|w| w.bytes).unwrap_or(0), cycles as f64 / 1e6));
}
