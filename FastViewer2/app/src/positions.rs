// Continue where you left off (1.x's positions.txt format): "seconds|path" lines, oldest first, 300 most recent.
// Phase 5: 1.x's own %APPDATA%\FastViewer\positions.txt, in place and in 1.x's format ("0.0" seconds), through
// fvmigrate::lists::positions. Several windows (and 1.x) share it: each save reads the file again and puts this
// window's change in (a window never wipes out another's places).
// `--positions <file>` for tests; test runs without it remember nothing.
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const MIN_VIDEO: f64 = 60.0;
pub const MIN_SONG: f64 = 600.0;
const KEEP: usize = 300;

static FILE: Mutex<Option<Option<PathBuf>>> = Mutex::new(None);

fn file() -> Option<PathBuf> {
    let mut g = FILE.lock().unwrap();
    g.get_or_insert_with(|| match crate::util::arg("--positions") {
        Some(p) => Some(PathBuf::from(p)),
        None if crate::util::arg("--test").is_some() => None,
        None => {
            Some(fvmigrate::lists::positions::file())
        }
    })
    .clone()
}

/// The remembered place of `p` (seconds), if any.
pub fn get(p: &Path) -> Option<f64> {
    let f = file()?;
    fvmigrate::lists::positions::get(&f, &p.to_string_lossy()).filter(|s| s.is_finite() && *s > 1.0)
}

#[allow(dead_code)]
fn _keep(_: &Path) {}

/// Remembers (Some) or forgets (None) the place of `p`; written at once (the file is small).
pub fn set(p: &Path, secs: Option<f64>) {
    let Some(f) = file() else { return };
    let _ = KEEP; // (fvmigrate keeps 1.x's 300)
    if let Err(e) = fvmigrate::lists::positions::set(&f, &p.to_string_lossy(), secs) {
        crate::util::log(&format!("positions: couldn't write {}: {e}", f.display()));
    }
}
