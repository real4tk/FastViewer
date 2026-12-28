// `--test capmeasure` (phase 4c chat 2): "Make captions automatically" through the window on a COPY of one of the user's
// files, for measuring against 1.32.1 (tests\capmeasure.ps1 runs it per file and engine; tests\capmeasure.py compares).
// Hidden and silent. Starts the job, waits as long as it takes (its own phases: the runner gives up on a step that
// waits over 60 s), then writes the lines the window shows as `<--out>\<stem>.app.srt` and logs the count and time.
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::sync::atomic::{AtomicU32, Ordering};

static PH: AtomicU32 = AtomicU32::new(0);
static T0: std::sync::Mutex<f64> = std::sync::Mutex::new(0.0);

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    if step == 1 {
        PH.store(1, Ordering::Relaxed);
    }
    let ph = PH.load(Ordering::Relaxed);
    let next = || PH.store(ph + 1, Ordering::Relaxed);
    match ph {
        1 => {
            if v.t_player().is_none() {
                return Some(0.25);
            }
            next();
            Some(1.0)
        }
        2 => {
            *T0.lock().unwrap() = crate::anim::now();
            v.t_cap_make(c);
            util::log(&format!("test capmeasure: started: {}", v.t_cap_running()));
            next();
            Some(0.5)
        }
        3 => {
            if v.t_cap_running() {
                return Some(0.5);
            }
            let took = crate::anim::now() - *T0.lock().unwrap();
            let cues = v.t_subs_cues();
            let out = std::path::PathBuf::from(util::arg("--out").unwrap_or_else(|| ".".into()));
            let stem = v.t_cur_path().file_stem().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
            let dst = out.join(format!("{stem}.app.srt"));
            let r = fvcaptions::subs::write_srt(&dst, &cues);
            util::log(&format!("test capmeasure: made {} lines in {took:.1} s ({:?}), job said {:?}, written {} {r:?}", cues.len(), v.t_card_text(c), v.t_cap_last(), dst.display()));
            util::log("test capmeasure end");
            c.acts.push(Act::Close);
            next();
            Some(10.0)
        }
        _ => Some(10.0),
    }
}
