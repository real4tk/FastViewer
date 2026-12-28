// `--test wheelmap` (13 Dec 2026). Report: in the mini player, scrolling to switch videos with the pointer over
// the white time bar at the bottom skipped through the video instead. Over the time bar the wheel must
// switch videos like anywhere else on the picture, in the mini player and the normal window; only the volume control
// and the skip buttons themselves (where they're visible) use the wheel for something else. Checked: nothing else on
// screen grabs the wheel unasked, also with real wheel steps.
//
// A sweep of the whole window, the normal window first, then the mini player: at every point (a grid over the window,
// finer over the bars, plus the middle, corners and edges of every control shown) the pointer moves there and ONE wheel
// step is posted to the window as Windows sends it (WM_MOUSEMOVE + WM_MOUSEWHEEL, screen coordinates: the window's own
// way, the UI first, then the viewer). What it changed is read back: the file, the volume, the speed, the skip seconds,
// the place in the video, or nothing. That must be what the rule says for the point (`Viewer::t_wheel_rule`):
//   the volume control: volume; the speed chip: speed (the user's round 2, 29 Nov); a skip button: its seconds;
//   the mini player's other buttons: nothing (1.x, the user's note of 30 Nov); everywhere else: the next / previous file.
// Points within 4 DIPs of one of those controls' edges are left out (the app counts 3 px around some of them).
// Control: `--seek-wheel` (the time bar skips 5 s a notch, as before) must FAIL.
// Folder tests\flash (a60.mp4, b120.mp4): the step goes to the other file (down on the first, up on the last).
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::cell::RefCell;

#[derive(Default, Clone)]
struct Probe {
    x: f32,
    y: f32,
    rule: &'static str,
    node: String,
    dir: i32,
    name: String,
    vol: f32,
    speed: f64,
    skip: (u32, u32),
    pos: f64,
}

#[derive(Default)]
struct St {
    ph: u32,
    bad: u32,
    mode: u8,
    pts: Vec<(f32, f32)>,
    i: usize,
    left_out: u32,
    probe: Option<Probe>,
    counts: Vec<(String, u32)>,
    wrong: Vec<String>,
    wait_from: f64,
}
thread_local! {
    static S: RefCell<St> = RefCell::new(St::default());
}
fn log(s: &str) {
    util::log(&format!("test wheelmap: {s}"));
}
fn chk(what: &str, ok: bool, d: &str) {
    if !ok {
        S.with(|s| s.borrow_mut().bad += 1);
    }
    log(&format!("{what}: {} {d}", if ok { "ok" } else { "FAILED" }));
}
fn scr(v: &Viewer, c: &Ctx, x: f32, y: f32) -> (i32, i32) {
    let r = crate::vtest_behind::client(windows::Win32::Foundation::HWND(v.t_hwnd() as _));
    (r.left + ((x * c.ui.scale).round() as i32 + c.ui.origin_px.0), r.top + ((y * c.ui.scale).round() as i32 + c.ui.origin_px.1))
}
fn post(v: &Viewer, msg: u32, wp: usize, px: i32, py: i32) {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    let lp = ((py as u32 & 0xffff) << 16 | (px as u32 & 0xffff)) as isize;
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(v.t_hwnd() as _)), msg, WPARAM(wp), LPARAM(lp));
    }
}
/// `--show --real-pointer` (VISIBLE, ask the user first): the real pointer and real wheel steps through Windows
/// (SendInput), the controls only (no grid), ~2 minutes.
fn real() -> bool {
    util::flag("--show") && util::flag("--real-pointer")
}
fn at(v: &Viewer, c: &Ctx, x: f32, y: f32) {
    if real() {
        let (sx, sy) = scr(v, c, x, y);
        crate::vtest_behind::mouse(sx, sy, windows::Win32::UI::Input::KeyboardAndMouse::MOUSE_EVENT_FLAGS(0));
        return;
    }
    post(v, windows::Win32::UI::WindowsAndMessaging::WM_MOUSEMOVE, 0, (x * c.ui.scale).round() as i32 + c.ui.origin_px.0, (y * c.ui.scale).round() as i32 + c.ui.origin_px.1);
}
fn wheel(v: &Viewer, c: &Ctx, x: f32, y: f32, n: i32) {
    if real() {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetCursorPos, WindowFromPoint, GA_ROOT};
        // a real wheel turn only while the pointer is on our own window (never into another app)
        let ours = unsafe {
            let mut p = windows::Win32::Foundation::POINT::default();
            let _ = GetCursorPos(&mut p);
            GetAncestor(WindowFromPoint(p), GA_ROOT).0 as usize == v.t_hwnd() as usize
        };
        if !ours {
            log("the pointer is not on our window: no real wheel turn");
            return;
        }
        let i = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: (n * 120) as u32, dwFlags: MOUSEEVENTF_WHEEL, time: 0, dwExtraInfo: 0 } } };
        unsafe {
            SendInput(&[i], std::mem::size_of::<INPUT>() as i32);
        }
        return;
    }
    let (sx, sy) = scr(v, c, x, y);
    let wp = ((n * 120) as i16 as u16 as usize) << 16;
    post(v, windows::Win32::UI::WindowsAndMessaging::WM_MOUSEWHEEL, wp, sx, sy);
}

/// The points to try: a grid over the window (finer over the bars at the top and the bottom), and the middle, the
/// corners (5 DIPs in) and the edge middles of every shown control.
fn points(v: &Viewer, c: &mut Ctx) -> Vec<(f32, f32)> {
    c.ui.layout();
    let (w, h) = (c.ui.w, c.ui.h);
    let mini = v.t_mini_now();
    let mut p = Vec::new();
    let (gx, gy) = if mini { (24.0, 16.0) } else { (50.0, 50.0) };
    let mut y = if real() { h } else { 4.0 };
    while y < h - 2.0 {
        let fine = !mini && (y < 60.0 || y > h - 150.0);
        let step_x = if fine { 25.0 } else { gx };
        let mut x = 4.0;
        while x < w - 2.0 {
            p.push((x, y));
            x += step_x;
        }
        y += if fine { 12.0 } else { gy };
    }
    for i in 0..c.ui.nodes.len() {
        if !c.ui.alive(i) || !c.ui.shown_all(i) {
            continue;
        }
        let r = c.ui.n(i).rect;
        if r.w < 6.0 || r.h < 4.0 || r.w > w * 0.9 && r.h > h * 0.5 {
            continue;
        }
        // (real: the controls of the bars only, their middle and two points on the time bar's line)
        if real() && !(r.y > h - 160.0 || mini) {
            continue;
        }
        let (l, t, rr, b) = (r.x + 5.0_f32.min(r.w / 3.0), r.y + 5.0_f32.min(r.h / 3.0), r.x + r.w - 5.0_f32.min(r.w / 3.0), r.y + r.h - 5.0_f32.min(r.h / 3.0));
        let all = [(r.cx(), r.cy()), (l, t), (rr, t), (l, b), (rr, b), (r.cx(), t), (r.cx(), b), (l, r.cy()), (rr, r.cy())];
        for q in if real() { vec![(r.cx(), r.cy()), (l, r.cy()), (rr, r.cy())] } else { all.to_vec() } {
            p.push(q);
        }
    }
    p.retain(|&(x, y)| x >= 1.0 && y >= 1.0 && x < w - 1.0 && y < h - 1.0);
    // one point per 4 DIPs
    let mut seen = std::collections::HashSet::new();
    p.retain(|&(x, y)| seen.insert(((x / 4.0) as i32, (y / 4.0) as i32)));
    p
}

fn state(v: &Viewer) -> (String, f32, f64, (u32, u32), f64) {
    (v.t_cur_name(), v.t_vol(), v.t_speed_now(), v.t_skip_secs(), v.t_player().map(|p| p.position()).unwrap_or(0.0))
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    if step == 1 {
        log(&format!("start ({}){}", if real() { "REAL pointer and real wheel steps (SendInput)" } else { "posted window messages, as Windows sends them" }, if util::flag("--seek-wheel") { "; CONTROL --seek-wheel: the time bar skips 5 s, must FAIL" } else { "" }));
        return Some(1.0);
    }
    v.t_bars(c.ui, true);
    if c.ui.layout_dirty {
        c.ui.layout();
    }
    let ph = S.with(|s| s.borrow().ph);
    let ready = v.t_player().map(|p| p.ready()).unwrap_or(false);
    let now = crate::anim::now();
    match ph {
        // ---- set-up: a playable video, paused, volume 0.5, speed 1, skip seconds 15 / 15 (room both ways)
        0 => {
            if !ready {
                return Some(0.2);
            }
            if v.t_player().map(|p| p.playing()).unwrap_or(false) {
                v.t_toggle_play(c);
            }
            v.t_volume(c, 0.5, false);
            v.t_speed(c, 1.0);
            // (to 5 s, then up two steps: 15 s, room both ways; the test's settings may start at the top, 60)
            for back in [true, false] {
                v.t_skip_wheel(c, back, -4.0);
                v.t_skip_wheel(c, back, 2.0);
            }
            S.with(|s| s.borrow_mut().ph = 1);
            Some(1.0)
        }
        // ---- a new sweep (0: the normal window, 1: the mini player)
        1 => {
            let mode = S.with(|s| s.borrow().mode);
            let pts = points(v, c);
            log(&format!("{}: {} points over {:.0}x{:.0}; skip seconds {:?}", if mode == 0 { "the normal window" } else { "the mini player" }, pts.len(), c.ui.w, c.ui.h, v.t_skip_secs()));
            S.with(|s| {
                let mut s = s.borrow_mut();
                s.pts = pts;
                s.i = 0;
                s.ph = 2;
            });
            Some(0.3)
        }
        // ---- the pointer to the next point, one wheel step there
        2 => {
            let (i, n, mode) = S.with(|s| (s.borrow().i, s.borrow().pts.len(), s.borrow().mode));
            if i >= n {
                S.with(|s| s.borrow_mut().ph = 5);
                return Some(0.1);
            }
            if !ready {
                return Some(0.1);
            }
            if v.t_player().map(|p| p.playing()).unwrap_or(false) {
                v.t_toggle_play(c);
                return Some(0.3);
            }
            let (x, y) = S.with(|s| s.borrow().pts[i]);
            let (rule, node, edge) = v.t_wheel_rule(c.ui, x, y);
            if edge {
                S.with(|s| {
                    let mut s = s.borrow_mut();
                    s.left_out += 1;
                    s.i += 1;
                });
                return Some(0.0);
            }
            let (name, vol, speed, skip, pos) = state(v);
            // toward the other file: down (next) on the first, up (previous) on the last
            let dir = if v.t_index_of(&name) == Some(0) { -1 } else { 1 };
            at(v, c, x, y);
            if real() {
                // (the real pointer needs a moment to arrive before the wheel turn goes where it is)
                S.with(|s| s.borrow_mut().probe = Some(Probe { x, y, rule, node, dir, name, vol, speed, skip, pos }));
                S.with(|s| s.borrow_mut().ph = 4);
                return Some(0.08);
            }
            wheel(v, c, x, y, dir);
            let _ = mode;
            S.with(|s| s.borrow_mut().probe = Some(Probe { x, y, rule, node, dir, name, vol, speed, skip, pos }));
            S.with(|s| s.borrow_mut().ph = 3);
            Some(0.3)
        }
        // ---- what it changed
        3 => {
            let p = S.with(|s| s.borrow().probe.clone()).unwrap();
            let (name, vol, speed, skip, pos) = state(v);
            let effect = if name != p.name {
                "file"
            } else if (vol - p.vol).abs() > 0.001 {
                "volume"
            } else if (speed - p.speed).abs() > 0.001 {
                "speed"
            } else if skip != p.skip {
                "skip"
            } else if (pos - p.pos).abs() > 2.0 {
                "time"
            } else {
                "nothing"
            };
            let key = format!("{} -> {}", p.rule, effect);
            let mode = S.with(|s| s.borrow().mode);
            S.with(|s| {
                let mut s = s.borrow_mut();
                match s.counts.iter_mut().find(|k| k.0 == key) {
                    Some(k) => k.1 += 1,
                    None => s.counts.push((key.clone(), 1)),
                }
                if effect != p.rule {
                    let what = if effect == "time" { format!("the video moved {:.1} s", pos - p.pos) } else { effect.to_string() };
                    s.wrong.push(format!("{} at {:.0},{:.0} over \"{}\": the wheel did {what}, the rule says {}", if mode == 0 { "window" } else { "mini" }, p.x, p.y, p.node, p.rule));
                }
            });
            // put back what changed (the file stays: the next step goes back the other way)
            match effect {
                "volume" => v.t_volume(c, p.vol, false),
                "speed" => v.t_speed(c, p.speed),
                "skip" => {
                    if skip.0 != p.skip.0 {
                        v.t_skip_wheel(c, true, -(p.dir as f32));
                    }
                    if skip.1 != p.skip.1 {
                        v.t_skip_wheel(c, false, -(p.dir as f32));
                    }
                }
                "time" => v.t_seek(p.pos),
                _ => {}
            }
            S.with(|s| {
                let mut s = s.borrow_mut();
                s.i += 1;
                s.ph = 2;
                s.wait_from = now;
            });
            // (the volume / speed number fades before the next point: it lies over the controls)
            Some(if effect == "volume" || effect == "speed" { 1.8 } else { 0.05 })
        }
        4 => {
            let p = S.with(|s| s.borrow().probe.clone()).unwrap();
            wheel(v, c, p.x, p.y, p.dir);
            S.with(|s| s.borrow_mut().ph = 3);
            Some(0.3)
        }
        // ---- a sweep done: the mini player next, or the end
        5 => {
            let mode = S.with(|s| s.borrow().mode);
            if mode == 0 {
                v.t_toggle_mini(c);
                S.with(|s| {
                    let mut s = s.borrow_mut();
                    s.mode = 1;
                    s.ph = 6;
                });
                return Some(1.5);
            }
            S.with(|s| s.borrow_mut().ph = 7);
            Some(0.1)
        }
        6 => {
            if !v.t_mini_now() {
                chk("the mini player is on", false, "");
                S.with(|s| s.borrow_mut().ph = 7);
                return Some(0.1);
            }
            S.with(|s| s.borrow_mut().ph = 1);
            Some(0.5)
        }
        7 => {
            let (counts, wrong, left) = S.with(|s| (s.borrow().counts.clone(), s.borrow().wrong.clone(), s.borrow().left_out));
            let total: u32 = counts.iter().map(|k| k.1).sum();
            log(&format!("rule -> what the wheel did: {} ({total} points, {left} at a control's edge left out)", counts.iter().map(|k| format!("{} x{}", k.0, k.1)).collect::<Vec<_>>().join(", ")));
            for w in wrong.iter().take(40) {
                log(&format!("WRONG {w}"));
            }
            let seek_points = counts.iter().filter(|k| k.0.starts_with("file")).map(|k| k.1).sum::<u32>();
            chk("every real wheel step did what the rule says (the time bar and everything else switches files)", wrong.is_empty() && total > if real() { 60 } else { 200 }, &format!("({} of {total} wrong)", wrong.len()));
            chk("the sweep reached the controls with a rule of their own", ["volume -> ", "skip -> "].iter().all(|r| counts.iter().any(|k| k.0.starts_with(r))) && seek_points > 0, "");
            let bad = S.with(|s| s.borrow().bad);
            log(&format!("end: {}", if bad == 0 { "all ok".to_string() } else { format!("{bad} FAILED") }));
            util::log("test wheelmap end");
            c.acts.push(Act::Close);
            Some(30.0)
        }
        _ => Some(1.0),
    }
}
