// `--test holdpill` (round 3, 6 Dec 2026), hidden and silent, on a video: the hold-for-speed "2x" (just
// "2x", like 1.32.1 and YouTube, and the 2x also moves in the edit mode):
//   not there until held -> held: "2x" in its pill, the video at 2x -> let go: gone -> the edit mode shows it (a
//   preview) -> dragged elsewhere -> held again: it shows THERE -> hidden from its edit-mode menu -> held: no pill
//   (the speed still 2x) -> reset.
use crate::util;
use crate::util::Rect;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::cell::RefCell;

#[derive(Default)]
struct St {
    ph: u32,
    bad: u32,
    r0: Option<Rect>,
    moved: Option<Rect>,
    /// a picture was asked for in this phase: act (let go / drag) only in the next step (a picture is drawn at the next
    /// paint; acting in the same step caught the pill already gone or moved)
    shot: bool,
}
thread_local! {
    static S: RefCell<St> = RefCell::new(St::default());
}
fn log(s: &str) {
    util::log(&format!("test holdpill: {s}"));
}
fn chk(what: &str, ok: bool, d: &str) {
    if !ok {
        S.with(|s| s.borrow_mut().bad += 1);
    }
    log(&format!("{what}: {} {d}", if ok { "ok" } else { "FAILED" }));
}
fn next() {
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.ph += 1;
        s.shot = false;
    });
}
/// true the first time (the picture is asked for: come back), false after
fn shoot(c: &mut Ctx, n: &str) -> bool {
    if S.with(|s| s.borrow().shot) {
        return false;
    }
    S.with(|s| s.borrow_mut().shot = true);
    crate::vtest::shot(c, n);
    true
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    if step == 1 {
        log("start");
        return Some(1.0);
    }
    let ph = S.with(|s| s.borrow().ph);
    match ph {
        0 => {
            if !v.t_player().map(|p| p.ready()).unwrap_or(false) {
                return Some(0.2);
            }
            if !v.t_player().map(|p| p.playing()).unwrap_or(false) {
                if let Some(p) = v.t_player() {
                    p.set_playing(true);
                }
                return Some(0.5);
            }
            chk("before a hold: no 2x on screen", v.t_pill_rect(c.ui, "hold").is_none(), "");
            v.t_press(c, true);
            next();
            Some(0.8)
        }
        1 => {
            if !S.with(|s| s.borrow().shot) {
                let _ = shoot(c, "hold_2x");
                return Some(0.3);
            }
            let r = v.t_pill_rect(c.ui, "hold");
            let b = v.t_button_rect(c.ui, "2x while held");
            log(&format!("held: pill {r:?}, speed {}", v.t_speed_now()));
            chk("held: the 2x pill shows", r.is_some() && b.is_some(), "");
            chk("... at 2x", (v.t_speed_now() - 2.0).abs() < 0.01, "");
            if let Some(r) = r {
                chk("... at the top in the middle (the design)", (r.cx() - c.ui.w / 2.0).abs() < 2.0 && r.y < 120.0, &format!("({:.0},{:.0} in {:.0} wide)", r.cx(), r.y, c.ui.w));
            }
            S.with(|s| s.borrow_mut().r0 = r);
            v.t_press(c, false);
            next();
            Some(0.6)
        }
        2 => {
            chk("let go: the 2x is gone", v.t_pill_rect(c.ui, "hold").is_none(), "");
            v.t_edit_start(c);
            next();
            Some(1.0)
        }
        3 => {
            let pills = v.t_pills(c.ui);
            let hold = pills.iter().find(|p| p.0 == "hold").copied();
            log(&format!("edit mode: {:?}", pills.iter().map(|p| p.0).collect::<Vec<_>>()));
            chk("the edit mode shows the 2x pill (movable)", hold.map(|h| h.2).unwrap_or(false), "");
            // (a frame round it like every bar: round 3, the frames were made before the pill showed)
            let framed = v.t_edit(c.ui).contains("hold");
            chk("... with a frame round it, like the other bars", framed, &v.t_edit(c.ui));
            if let Some((_, r, _)) = hold {
                chk("... at its place, the top middle", (r.cx() - c.ui.w / 2.0).abs() < 2.0 && r.y < 120.0, &format!("({:.0},{:.0})", r.cx(), r.y));
            }
            if shoot(c, "hold_edit") {
                return Some(0.3);
            }
            if let Some((_, r, _)) = hold {
                let to = (r.cx() - 260.0, r.cy() + 180.0);
                v.t_drag(c, (r.cx(), r.cy()), to);
            }
            next();
            Some(0.8)
        }
        4 => {
            let r = v.t_pill_rect(c.ui, "hold");
            let r0 = S.with(|s| s.borrow().r0);
            log(&format!("after the drag: {r:?} (was {r0:?})"));
            let moved = match (r, r0) {
                (Some(r), Some(r0)) => (r.cx() - (r0.cx() - 260.0)).abs() < 16.0 && (r.cy() - (r0.cy() + 180.0)).abs() < 16.0,
                _ => false,
            };
            chk("dragged in the edit mode: it moved", moved, "");
            S.with(|s| s.borrow_mut().moved = r);
            v.t_edit_end(c);
            next();
            Some(0.8)
        }
        5 => {
            chk("the edit mode left: no 2x on screen", v.t_pill_rect(c.ui, "hold").is_none(), "");
            v.t_press(c, true);
            next();
            Some(0.8)
        }
        6 => {
            let r = v.t_pill_rect(c.ui, "hold");
            let m = S.with(|s| s.borrow().moved);
            log(&format!("held again: {r:?} (placed at {m:?})"));
            let same = match (r, m) {
                (Some(r), Some(m)) => (r.cx() - m.cx()).abs() < 2.0 && (r.cy() - m.cy()).abs() < 2.0,
                _ => false,
            };
            chk("held again: the 2x shows where it was put", same, "");
            if shoot(c, "hold_moved") {
                return Some(0.3);
            }
            v.t_press(c, false);
            next();
            Some(0.6)
        }
        7 => {
            // hide it from its own menu in the edit mode
            v.t_edit_start(c);
            next();
            Some(1.0)
        }
        8 => {
            let r = v.t_pill_rect(c.ui, "hold").unwrap_or_default();
            let menu = v.t_edit_context(c, r.cx(), r.cy());
            log(&format!("its menu: {menu}"));
            chk("its menu names it", menu.contains("2x while you hold"), "");
            let hid = v.t_edit_pick(c, "Hide this bar");
            chk("Hide this bar", hid, "");
            v.t_edit_end(c);
            next();
            Some(0.8)
        }
        9 => {
            v.t_press(c, true);
            next();
            Some(0.8)
        }
        10 => {
            chk("hidden: no 2x pill while held", v.t_pill_rect(c.ui, "hold").is_none(), "");
            chk("... the hold still plays at 2x", (v.t_speed_now() - 2.0).abs() < 0.01, &format!("({})", v.t_speed_now()));
            v.t_press(c, false);
            let bad = S.with(|s| s.borrow().bad);
            log(&format!("end: {}", if bad == 0 { "all ok".to_string() } else { format!("{bad} FAILED") }));
            util::log("test holdpill end");
            c.acts.push(Act::Close);
            Some(30.0)
        }
        _ => Some(1.0),
    }
}
