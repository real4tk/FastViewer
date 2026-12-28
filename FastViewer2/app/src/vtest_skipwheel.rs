// `--test skipwheel` (phase 4c chat 2, the user's idea of 6 Dec): the wheel over a skip button changes its seconds
// (Settings' choices 5 10 15 30 60: up = more, down = fewer), the number in the button follows at once, the file never
// changes; a touchpad's quarter notches add up; the wheel elsewhere still switches files. Hidden, silent; any folder
// with 2+ videos (tests\subs). Control: `--no-skip-wheel` (the wheel over a skip button switched files): FAILS.
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::sync::atomic::{AtomicU32, Ordering};

static BAD: AtomicU32 = AtomicU32::new(0);
static NAME: std::sync::Mutex<String> = std::sync::Mutex::new(String::new());

fn chk(what: &str, ok: bool, detail: &str) {
    if !ok {
        BAD.fetch_add(1, Ordering::Relaxed);
    }
    util::log(&format!("test skipwheel: {what}: {}{}", if ok { "ok" } else { "FAILED" }, if detail.is_empty() { String::new() } else { format!(" {detail}") }));
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    match step {
        1 => {
            BAD.store(0, Ordering::Relaxed);
            if v.t_player().is_none() {
                return None;
            }
            v.t_bars(c.ui, true);
            c.ui.layout();
            Some(1.0)
        }
        2 => {
            c.ui.layout();
            let b = v.t_skip_btns(c.ui);
            if b.len() != 2 {
                chk("two skip buttons", false, &format!("{}", b.len()));
                return Some(0.5);
            }
            *NAME.lock().unwrap() = v.t_cur_name();
            let start = v.t_skip_secs();
            let (back, fwd) = (b[0].0, b[1].0);
            v.t_wheel(c, back.cx(), back.cy(), 1.0);
            chk("up on skip back: 10 -> 15", v.t_skip_secs().0 == 15, &format!("{start:?} -> {:?}", v.t_skip_secs()));
            for _ in 0..3 {
                v.t_wheel(c, back.cx(), back.cy(), 1.0);
            }
            chk("more up: 30, 60, stays 60", v.t_skip_secs().0 == 60, &format!("{:?}", v.t_skip_secs()));
            v.t_wheel(c, back.cx(), back.cy(), -1.0);
            v.t_wheel(c, back.cx(), back.cy(), -1.0);
            chk("down twice: 15", v.t_skip_secs().0 == 15, &format!("{:?}", v.t_skip_secs()));
            // (a pause: a scroll that slides from one control onto another is swallowed, by design)
            Some(0.8)
        }
        3 => {
            c.ui.layout();
            let b = v.t_skip_btns(c.ui);
            let fwd = b[1].0;
            for _ in 0..3 {
                v.t_wheel(c, fwd.cx(), fwd.cy(), -0.25);
            }
            chk("three quarter notches down on skip forward: still 30", v.t_skip_secs().1 == 30, &format!("{:?}", v.t_skip_secs()));
            v.t_wheel(c, fwd.cx(), fwd.cy(), -0.25);
            chk("the fourth: 15", v.t_skip_secs().1 == 15, &format!("{:?}", v.t_skip_secs()));
            c.ui.layout();
            let labels: Vec<String> = v.t_skip_btns(c.ui).into_iter().map(|x| x.1).collect();
            chk("the buttons show 15 and 15", labels == ["15", "15"], &format!("{labels:?}"));
            let was = NAME.lock().unwrap().clone();
            chk("the file never changed", v.t_cur_name() == was, &format!("{} (was {was})", v.t_cur_name()));
            crate::vtest::shot(c, "skipwheel");
            Some(1.0)
        }
        4 => {
            // the stage, after a pause: the wheel switches files as before
            let r = c.ui.n(v.t_stage()).rect;
            v.t_wheel(c, r.cx(), r.y + r.h * 0.3, -1.0);
            Some(1.0)
        }
        5 => {
            let was = NAME.lock().unwrap().clone();
            chk("the wheel on the picture still switches files", v.t_cur_name() != was, &v.t_cur_name());
            util::log("test skipwheel end");
            util::log(&format!("test skipwheel: {}", if BAD.load(Ordering::Relaxed) == 0 { "all ok".to_string() } else { format!("{} FAILED", BAD.load(Ordering::Relaxed)) }));
            c.acts.push(Act::Close);
            Some(10.0)
        }
        _ => Some(10.0),
    }
}
