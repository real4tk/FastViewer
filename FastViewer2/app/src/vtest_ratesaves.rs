// `--test ratesaves` (round 6, 6 Dec 2026), hidden. Report: a saved clip was 30 fps from a 24 fps original.
// Every save must keep the original frame rate (and variable frame rate as it is), like 1.32.1, with a test that
// compares the frame rate and frame count of the source part with the result, for every kind of save.
// Every kind of save the editor makes, one after the other, on a work copy (tests\rate.ps1 makes it and checks each
// result against its source part with `fvtool rate`). Each is logged as
//   "save <kind> | src <file> | from <s> | to <s> | speed <x> | out <file>"
// The file is copied first (to "before <kind>.mp4" in the save folder): that copy is the source of the check (the saves
// over the file replace it). Run with `--save-to <dir>`.
// Not here, on purpose (as in 1.32.1): a GIF (15 pictures a second at most) and Send to Discord when a part only
// fits its size at a lower rate (a 60 fps part for 20 MB): the rate is then lowered evenly. A Discord send that fits
// as it is keeps the rate (checked here).
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::cell::RefCell;
use std::path::PathBuf;
use std::time::SystemTime;

#[derive(Default)]
struct St {
    i: usize,
    started: bool,
    src: PathBuf,
    from: f64,
    to: f64,
    speed: f64,
    before: Option<SystemTime>,
}
thread_local! {
    static S: RefCell<St> = RefCell::new(St::default());
}
fn log(s: &str) {
    util::log(&format!("test ratesaves: {s}"));
}
fn save_dir() -> PathBuf {
    PathBuf::from(util::arg("--save-to").unwrap_or_else(|| ".".into()))
}
/// The newest file in the save folder written after `since`.
fn newest(since: SystemTime) -> Option<PathBuf> {
    std::fs::read_dir(save_dir())
        .ok()?
        .flatten()
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .filter(|(t, p)| *t >= since && !p.file_name().map(|n| { let n = n.to_string_lossy(); n.starts_with("before ") || n.starts_with("after ") }).unwrap_or(false))
        .max_by_key(|(t, _)| *t)
        .map(|(_, p)| p)
}

// (kind, speed, part as fractions of the video: from, to; None = the whole video)
const KINDS: [(&str, f64, Option<(f64, f64)>); 11] = [
    ("Save clip", 1.0, Some((0.2, 0.6))),
    ("Smaller file", 1.0, Some((0.2, 0.6))),
    ("Compatible copy", 1.0, Some((0.2, 0.6))),
    ("Save without sound", 1.0, Some((0.2, 0.6))),
    ("Send to Discord 20 MB", 1.0, Some((0.3, 0.45))),
    ("Save clip at 1.5x (Keep speed)", 1.5, Some((0.2, 0.6))),
    ("Save clip at 0.5x (Keep speed)", 0.5, Some((0.3, 0.45))),
    ("crop Save a copy", 1.0, None),
    ("crop Save (over the file)", 1.0, None),
    ("Replace original", 1.0, Some((0.2, 0.8))),
    ("Replace original without sound", 1.0, Some((0.1, 0.9))),
];

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    if step == 1 {
        log("start");
        return Some(1.0);
    }
    let d = v.t_video_ready().unwrap_or(0.0);
    if d <= 0.0 {
        return Some(0.2);
    }
    let (i, started) = S.with(|s| (s.borrow().i, s.borrow().started));
    if i >= KINDS.len() {
        log("end");
        util::log("test ratesaves end");
        c.acts.push(Act::Close);
        return Some(30.0);
    }
    let (kind, speed, part) = KINDS[i];
    if started {
        // waiting for the job
        if v.t_job().0 {
            return Some(0.3);
        }
        let last = v.t_job().1.unwrap_or_default();
        let st = S.with(|s| (s.borrow().src.clone(), s.borrow().from, s.borrow().to, s.borrow().speed, s.borrow().before));
        let over = kind.starts_with("crop Save (") || kind.starts_with("Replace");
        // (a save over the file: its result copied at once, as later saves replace the file again)
        let out = if over {
            let a = save_dir().join(format!("after {}.mp4", kind.replace([' ', '(', ')', '.'], "_")));
            std::fs::copy(v.t_cur_path(), &a).ok().map(|_| a)
        } else {
            st.4.and_then(newest)
        };
        let ok = last.starts_with("done") || last.starts_with("replaced");
        log(&format!(
            "save {kind} | src {} | from {:.4} | to {:.4} | speed {} | out {}{}",
            st.0.display(),
            st.1,
            st.2,
            st.3,
            out.map(|p| p.display().to_string()).unwrap_or_else(|| "none".into()),
            if ok { String::new() } else { format!(" | FAILED: {last}") }
        ));
        S.with(|s| {
            let mut s = s.borrow_mut();
            s.i += 1;
            s.started = false;
        });
        // (the file may have been replaced: its new length is read again next step)
        return Some(1.5);
    }
    // start the next save
    let cur = v.t_cur_path();
    // (the source as it is now, for the check: later saves replace the file)
    let src = save_dir().join(format!("before {}.mp4", kind.replace([' ', '(', ')', '.'], "_")));
    if std::fs::copy(&cur, &src).is_err() {
        log(&format!("{kind}: FAILED copying the file first"));
    }
    let crop = kind.starts_with("crop");
    if crop {
        if v.t_trim().is_some() {
            v.t_do(c, "trim");
            return Some(1.0);
        }
        if v.t_crop().is_none() {
            v.t_crop_toggle(c);
            return Some(1.2);
        }
    } else if v.t_trim().is_none() {
        if v.t_crop().is_some() {
            v.t_crop_toggle(c);
        }
        v.t_do(c, "trim");
        return Some(1.5);
    }
    let (a, b) = part.map(|(x, y)| (d * x, d * y)).unwrap_or((0.0, d));
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.started = true;
        s.src = src;
        s.from = a;
        s.to = b;
        s.speed = speed;
        s.before = Some(SystemTime::now() - std::time::Duration::from_millis(50));
    });
    if crop {
        v.t_crop_set(c, [0.1, 0.12, 0.8, 0.76], 0);
        v.t_crop_save(c, kind.contains("over the file"));
        return Some(0.5);
    }
    v.t_speed(c, speed);
    v.t_trim_set(c, a, b);
    match kind {
        "Smaller file" => v.t_trim_menu(c, 2),
        "Compatible copy" => v.t_trim_menu(c, 3),
        "Save without sound" => v.t_trim_menu(c, 5),
        "Send to Discord 20 MB" => v.t_trim_menu(c, 20 + 20),
        "Replace original" => v.t_trim_replace_confirm(c),
        "Replace original without sound" => v.t_trim_replace_mute_confirm(c),
        _ => v.t_trim_menu(c, 1),
    }
    Some(0.5)
}
