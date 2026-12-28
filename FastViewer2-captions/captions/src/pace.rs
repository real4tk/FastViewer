// How fast each step of "Make captions" runs on this PC, learned from the jobs before (so the card's line moves
// evenly with the real work, also where the step itself tells nothing until it's done: Parakeet writes sound up to
// 5 minutes in one piece, the language check is one quiet helper run). Kept in `speeds.txt` beside the stored
// captions (1.x never reads it). Only a guess for the line: nothing else depends on it.
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static SPEEDS: Mutex<Option<(PathBuf, HashMap<String, f64>)>> = Mutex::new(None);

/// First guesses before anything was measured (this PC, Dec 2026: listening ~150x, Parakeet ~8x, Whisper small ~4x,
/// large ~1.6x; the language check ~4 s).
fn default_of(key: &str) -> f64 {
    match key {
        "listen" => 150.0,
        "detect" => 4.0,
        "parakeet" => 8.0,
        "whisper-small" => 4.0,
        "whisper-large" => 1.6,
        _ => 4.0,
    }
}

fn with<R>(dir: &Path, f: impl FnOnce(&mut HashMap<String, f64>) -> R) -> R {
    let file = dir.join("speeds.txt");
    let mut g = SPEEDS.lock().unwrap_or_else(|e| e.into_inner());
    if g.as_ref().is_none_or(|(p, _)| *p != file) {
        let mut m = HashMap::new();
        if let Ok(t) = std::fs::read_to_string(&file) {
            for l in t.lines() {
                if let Some((k, v)) = l.split_once('=') {
                    if let Ok(v) = v.trim().parse::<f64>() {
                        if v.is_finite() && v > 0.0 {
                            m.insert(k.trim().to_string(), v);
                        }
                    }
                }
            }
        }
        *g = Some((file, m));
    }
    f(&mut g.as_mut().unwrap().1)
}

/// The speed (sound seconds per second of work; for "detect": seconds it takes) learned for `key`.
pub fn get(dir: &Path, key: &str) -> f64 {
    with(dir, |m| m.get(key).copied().unwrap_or_else(|| default_of(key)))
}

/// Learns a measured value (half the old, half the new: one odd run doesn't throw the next line off much).
pub fn learn(dir: &Path, key: &str, value: f64) {
    if !value.is_finite() || value <= 0.0 {
        return;
    }
    let text = with(dir, |m| {
        let old = m.get(key).copied().unwrap_or(value);
        m.insert(key.to_string(), (old + value) / 2.0);
        let mut keys: Vec<_> = m.keys().cloned().collect();
        keys.sort();
        keys.iter().map(|k| format!("{k}={:.3}\r\n", m[k])).collect::<String>()
    });
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::write(dir.join("speeds.txt"), text);
}

/// The share of the line a step with an estimated time has spent after `elapsed` seconds: straight with the time up
/// to 90 %, then slower and slower towards 99 % (a step that takes longer than guessed never looks finished).
pub fn eased(elapsed: f64, expected: f64) -> f64 {
    let x = if expected > 0.0 { elapsed / expected } else { 1.0 };
    if x < 0.9 { x.max(0.0) } else { 0.9 + 0.09 * (1.0 - (-(x - 0.9) / 0.3).exp()) }
}
