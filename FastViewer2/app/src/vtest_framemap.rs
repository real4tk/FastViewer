// `--test framemap` (phase 4a: 1.32.0's B-frame check for 2.0's player).
// The clip spells each frame's number in eight black / white columns (left = lowest bit; tests\make-framemap.sh:
// brightness only, so no colour matrix can change it). The viewer must show frame floor(t x fps) at every time
// asked, paused and playing.
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::sync::Mutex;

struct Fm {
    plan: Vec<(f64, String)>,
    right: u32,
    wrong: u32,
}
static FM: Mutex<Fm> = Mutex::new(Fm { plan: Vec::new(), right: 0, wrong: 0 });
static BASE: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(0);

fn frame(v: &Viewer) -> Option<(f64, i32)> {
    let p = v.t_player()?;
    let (t, n) = crate::player::shown_bits(&p.sh)?;
    Some((t, n as i32))
}

fn count(ok: bool) {
    let mut g = FM.lock().unwrap();
    if ok {
        g.right += 1
    } else {
        g.wrong += 1
    }
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let fps: f64 = util::arg("--fps").and_then(|s| s.parse().ok()).unwrap_or(30.0);
    let key: f64 = util::arg("--key").and_then(|s| s.parse().ok()).unwrap_or(60.0);
    if step == 1 {
        let Some(p) = v.t_player() else { return None };
        if !p.ready() {
            return None;
        }
        let mut plan: Vec<(f64, String)> = Vec::new();
        let mid = |n: f64| (n + 0.5) / fps;
        for n in 0..5 {
            plan.push((mid(n as f64), format!("middle of frame {n}")));
        }
        for n in [key - 3.0, key - 2.0, key - 1.0, key, key + 1.0] {
            plan.push((mid(n), format!("middle of frame {n} (key frame at {key})")));
        }
        plan.push((mid(104.0), "far jump to frame 104".into()));
        for k in 1..=8 {
            plan.push((mid(104.0) + k as f64 * 0.5 / fps, format!("half-frame step {k}")));
        }
        plan.push((mid(2.0 * key - 1.0), format!("just before the key frame at {}", 2.0 * key)));
        plan.push((mid(1.0), "back to frame 1".into()));
        for n in [100.0, 101.0, 102.0, 103.0] {
            plan.push((n / fps + 0.0005, format!("0.5 ms into frame {n}")));
            plan.push(((n + 1.0) / fps - 0.0015, format!("1.5 ms before the end of frame {n}")));
            plan.push((n / fps, format!("exactly at frame {n}")));
        }
        plan.push((mid(1.0), "back to frame 1 for the frame steps".into()));
        let shift = crate::mp4::tracks(&v.t_cur_path()).iter().find(|t| t.is_video()).map(|t| t.shift()).unwrap_or(0.0);
        util::log(&format!("test framemap: {} fps asked, file says {:.3} fps, picture track shift {:.4} s", fps, p.format().map(|f| f.fps).unwrap_or(0.0), shift));
        *FM.lock().unwrap() = Fm { plan, right: 0, wrong: 0 };
        return Some(0.1);
    }
    let n_plan = FM.lock().unwrap().plan.len() as u32;
    // steps 2 .. 2 + 2 x plan: jump, then read
    if step < 2 + 2 * n_plan {
        let k = ((step - 2) / 2) as usize;
        let (t, what) = FM.lock().unwrap().plan[k].clone();
        if (step - 2) % 2 == 0 {
            v.t_seek(t);
            return Some(0.3);
        }
        let Some((st, n)) = frame(v) else { return None };
        // --start: the file's own first picture time (a fragmented MP4 without an edit list starts its pictures late)
        let start: f64 = util::arg("--start").and_then(|s| s.parse().ok()).unwrap_or(0.0);
        let want = (((t - start) * fps + 1e-6).floor() as i32).max(0);
        count(n == want);
        util::log(&format!("test framemap: {what}: asked {t:.4} s, shows frame {n} (stamped {st:.4}), want {want} {}", if n == want { "ok" } else { "WRONG" }));
        return Some(0.02);
    }
    let s2 = step - (2 + 2 * n_plan);
    match s2 {
        0 => {
            // step on, on, back from the frame up now
            let Some((_, n)) = frame(v) else { return None };
            BASE.store(n, std::sync::atomic::Ordering::Relaxed);
            if let Some(p) = v.t_player() {
                p.step_frame(true);
            }
            Some(0.3)
        }
        1..=3 => {
            let Some((_, n)) = frame(v) else { return None };
            let want = BASE.load(std::sync::atomic::Ordering::Relaxed) + [1, 2, 1][(s2 - 1) as usize];
            count(n == want);
            util::log(&format!("test framemap: frame step {s2}: shows frame {n}, want {want} {}", if n == want { "ok" } else { "WRONG" }));
            if let Some(p) = v.t_player() {
                p.step_frame(s2 == 1);
            }
            Some(0.3)
        }
        4 => {
            v.t_seek(0.0);
            Some(0.4)
        }
        5 => {
            if let Some(p) = v.t_player() {
                p.set_playing(true);
            }
            Some(0.25)
        }
        // playing: the picture on screen must be the frame of its own time stamp, and close to the clock's
        6..=45 => {
            if let Some((st, n)) = frame(v) {
                let pos = v.t_player().map(|p| p.position()).unwrap_or(0.0);
                let start: f64 = util::arg("--start").and_then(|s| s.parse().ok()).unwrap_or(0.0);
                let want = ((st - start) * fps + 0.5).floor() as i32;
                let pos = pos - start;
                let by_clock = (pos * fps).floor() as i32;
                let ok = n == want && (n - by_clock).abs() <= 2;
                count(ok);
                if !ok || s2 % 8 == 6 {
                    util::log(&format!("test framemap: playing: frame {n} stamped {st:.4} (frame {want} by its stamp), clock {pos:.4} (frame {by_clock}) {}", if ok { "ok" } else { "WRONG" }));
                }
            }
            Some(0.043)
        }
        _ => {
            {
                let g = FM.lock().unwrap();
                util::log(&format!("test framemap: {} right, {} wrong", g.right, g.wrong));
            }
            util::log("test framemap end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}
