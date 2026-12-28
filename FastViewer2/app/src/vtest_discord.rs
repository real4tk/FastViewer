// `--test discordfit` (phase 4b chat 3, 6 Dec 2026), run by tests\discord.ps1 on scratch copies:
//   Send to Discord on a small HEVC file (2.5 MB, already under the size) re-encoded it. Right, but without a reason it
//    looked like a bug: when a file already fits but still has to be re-encoded, the message says why. Files that
//    already fit and need no change (H.264 .mp4, no trim, no sound mix) must still be copied as they are, instantly.
//   a_hevc.mp4 (HEVC, 8.5 MB): Send to Discord (10 MB) from the trim bar, the whole video: made anew as H.264, and
//                              the message says why
//   b_h264.mp4 (H.264, 2 MB):  the same: copied as it is (no picture encoded), in well under a second, no reason
//   c_<long name>.mp4 (a real 576x576 HEVC clip, 2.6 MB, 42 s; 6 Dec round 3: it took ~10 s and came out 6.0 MB,
//                              2.4x bigger): converted at 1.32.1's quality or better (2.0 must never look worse than 1.x), no bigger than 1.32.1's 5.72 MB copy;
//                              the long name shortened with "…" in the message; the time logged
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::cell::RefCell;

#[derive(Default)]
struct St {
    ph: u32,
    t0: f64,
    bad: u32,
}
thread_local! {
    static S: RefCell<St> = RefCell::new(St::default());
}
fn log(s: &str) {
    util::log(&format!("test discordfit: {s}"));
}
fn chk(what: &str, ok: bool, d: &str) {
    if !ok {
        S.with(|s| s.borrow_mut().bad += 1);
    }
    log(&format!("{what}: {} {d}", if ok { "ok" } else { "FAILED" }));
}
fn ph() -> u32 {
    S.with(|s| s.borrow().ph)
}
fn next() {
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.ph += 1;
        s.t0 = crate::anim::now();
    });
}
fn since() -> f64 {
    S.with(|s| crate::anim::now() - s.borrow().t0)
}
fn busy(v: &Viewer) -> bool {
    v.t_job().0
}
/// "done 0.27 s: ..." -> 0.27
fn took(line: &str) -> f64 {
    line.strip_prefix("done ").and_then(|r| r.split(' ').next()).and_then(|x| x.parse().ok()).unwrap_or(99.0)
}
fn discord(v: &mut Viewer, c: &mut Ctx) {
    if v.t_trim().is_none() {
        v.t_do(c, "trim");
    }
    let d = v.t_video_ready().unwrap_or(0.0);
    v.t_trim_set(c, 0.0, d);
    v.t_trim_menu(c, 20 + 20); // Send to Discord, 20 MB (10 MB is gone: round 5)
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    if step == 1 {
        S.with(|s| s.borrow_mut().t0 = crate::anim::now());
        log("start");
        return Some(1.0);
    }
    match ph() {
        0 | 2 => {
            if v.t_video_ready().is_none() {
                return if since() > 15.0 { end(c, "the video never got ready") } else { Some(0.2) };
            }
            discord(v, c);
            next();
            Some(0.3)
        }
        1 => {
            if busy(v) {
                return if since() > 120.0 { end(c, "the job never ended") } else { Some(0.2) };
            }
            let line = v.t_job().1.unwrap_or_default();
            let card = v.t_card_text(c);
            log(&format!("HEVC: {line}"));
            log(&format!("HEVC card: {card}"));
            chk("a small HEVC file: made anew as H.264", line.contains("H.264") && !line.contains("picture: copied"), "");
            chk("... and the message says why", card.contains("Converted so it plays in Discord"), &format!("({card})"));
            if v.t_trim().is_some() {
                v.t_do(c, "trim");
            }
            v.t_do(c, "next");
            next();
            Some(1.0)
        }
        3 => {
            if busy(v) {
                return if since() > 120.0 { end(c, "the job never ended") } else { Some(0.2) };
            }
            let line = v.t_job().1.unwrap_or_default();
            let card = v.t_card_text(c);
            log(&format!("H.264: {line}"));
            log(&format!("H.264 card: {card}"));
            chk("a small H.264 MP4: copied as it is (no picture encoded)", line.contains("already small enough") && line.contains("picture: copied as it is") && !line.contains("encoded as"), "");
            chk("... instantly", took(&line) < 1.0, &format!("({:.2} s)", took(&line)));
            chk("... and no reason in the message", !card.contains("so it plays in Discord") && card.contains("Paste it in Discord with Ctrl+V"), &format!("({card})"));
            if v.t_trim().is_some() {
                v.t_do(c, "trim");
            }
            v.t_do(c, "next");
            next();
            Some(1.0)
        }
        4 => {
            if v.t_video_ready().is_none() {
                return if since() > 15.0 { end(c, "the video never got ready") } else { Some(0.2) };
            }
            discord(v, c);
            next();
            Some(0.3)
        }
        5 => {
            if busy(v) {
                return if since() > 120.0 { end(c, "the job never ended") } else { Some(0.2) };
            }
            let line = v.t_job().1.unwrap_or_default();
            let card = v.t_card_text(c);
            log(&format!("the user's clip: {line}"));
            log(&format!("the user's clip card: {card}"));
            let src = v.t_cur_path();
            let orig = std::fs::metadata(&src).map(|m| m.len()).unwrap_or(1) as f64;
            let save = util::arg("--save-to").map(std::path::PathBuf::from).unwrap_or_default();
            let out = std::fs::read_dir(&save).map(|r| r.flatten().map(|e| e.path()).filter(|p| crate::files::name(p).starts_with("c_")).collect::<Vec<_>>()).unwrap_or_default();
            let size = out.first().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len()).unwrap_or(0) as f64;
            log(&format!("the user's clip: {:.2} MB -> {:.2} MB ({:.2}x) in {:.2} s", orig / 1e6, size / 1e6, size / orig, took(&line)));
            chk("the user's clip: at 1.32.1's quality, no bigger than its copy (5.72 MB) and well under the limit", size > orig * 1.5 && size <= 5.72e6, &format!("({:.2} MB)", size / 1e6));
            chk("... the message says why", card.contains("Converted so it plays in Discord"), "");
            chk("... the long name shortened with \u{2026}", card.contains('\u{2026}') && !card.contains(&crate::files::name(&src)), &format!("({card})"));
            end(c, "done")
        }
        _ => end(c, "done"),
    }
}

fn end(c: &mut Ctx, why: &str) -> Option<f64> {
    let bad = S.with(|s| s.borrow().bad);
    log(&format!("end ({why}): {}", if bad == 0 { "all ok".to_string() } else { format!("{bad} FAILED") }));
    util::log("test discordfit end");
    c.acts.push(Act::Close);
    Some(30.0)
}
