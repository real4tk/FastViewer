// `--test wheelvol` (round 4, 6 Dec 2026). Report: after scrolling the volume, moving the mouse off the volume control
// and scrolling to switch videos, the switching didn't work for about a second. As soon as the mouse has left the
// volume control, the wheel must switch videos straight away. Only a scroll that's still going on while the pointer
// slides off may stay on the volume. Tested with real wheel steps and real mouse moves.
//
// Hidden (default): the mouse and the wheel as WINDOW MESSAGES posted to the window (WM_MOUSEMOVE / WM_MOUSEWHEEL with
// screen coordinates), so they take the window's own way (window.rs: the UI first, then the viewer).
// `--show --real-pointer` (VISIBLE, ask the user first): real mouse moves and real wheel steps through Windows
// (SendInput) at the window's place on the screen.
// Control: `--wheel-gap-old` (the volume number blocks the wheel again): "switches at once" must FAIL.
// Round 5 (6 Dec 2026). Report: sliding off the volume while still scrolling kept changing the
// volume and the video looked a bit glitchy. Better: once the pointer leaves the volume, the ongoing scroll does nothing
// at all (no volume, no switching) until a pause, then the next scroll switches videos. The steps off the control
// within the gap now must do nothing at all; control `--wheel-cont-old` (round 4: they changed the volume) must FAIL.
// Part E measures the video while the wheel turns the volume: pictures shown / dropped / late per second, without
// and with a fast scroll on the speaker, and the time each wheel step takes the window (`--wheel-debug` in the log).
//
// Folder tests\flash: b120.mp4 (start) -> wheel up = previous = a60.mp4 -> wheel down = next = b120.mp4.
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::cell::RefCell;

#[derive(Default)]
struct St {
    ph: u32,
    bad: u32,
    name0: String,
    vol: f32,
    t_wheel: f64,
    /// part E: (clock, presented, skipped, late) at the start of a stretch; the largest gap between steps
    m0: (f64, u64, u64, u64),
    d0: (u64, u64, u64, u64),
    last_step: f64,
    worst_step: f64,
    base: (f64, f64, f64),
}
thread_local! {
    static S: RefCell<St> = RefCell::new(St::default());
}
fn log(s: &str) {
    util::log(&format!("test wheelvol: {s}"));
}
fn chk(what: &str, ok: bool, d: &str) {
    if !ok {
        S.with(|s| s.borrow_mut().bad += 1);
    }
    log(&format!("{what}: {} {d}", if ok { "ok" } else { "FAILED" }));
}
fn next() {
    S.with(|s| s.borrow_mut().ph += 1);
}
fn real() -> bool {
    util::flag("--show") && util::flag("--real-pointer")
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
/// The pointer to (x, y) (window DIPs).
fn at(v: &Viewer, c: &Ctx, x: f32, y: f32) {
    if real() {
        let (sx, sy) = scr(v, c, x, y);
        crate::vtest_behind::mouse(sx, sy, windows::Win32::UI::Input::KeyboardAndMouse::MOUSE_EVENT_FLAGS(0));
    } else {
        post(v, windows::Win32::UI::WindowsAndMessaging::WM_MOUSEMOVE, 0, ((x * c.ui.scale).round() as i32 + c.ui.origin_px.0), ((y * c.ui.scale).round() as i32 + c.ui.origin_px.1));
    }
}
/// One wheel step (+1 = away from the user = up) where the pointer is.
fn wheel(v: &Viewer, c: &Ctx, x: f32, y: f32, n: i32) {
    S.with(|s| s.borrow_mut().t_wheel = crate::anim::now());
    if real() {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetCursorPos, WindowFromPoint, GA_ROOT};
        // a real wheel turn only while the pointer is on our own window (never into another app)
        let ours = unsafe {
            let mut p = windows::Win32::Foundation::POINT::default();
            let _ = GetCursorPos(&mut p);
            let w = WindowFromPoint(p);
            GetAncestor(w, GA_ROOT).0 as usize == v.t_hwnd() as usize
        };
        if !ours {
            chk("the pointer on our window for a real wheel turn (skipped)", false, "");
            return;
        }
        let i = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: (n * 120) as u32, dwFlags: MOUSEEVENTF_WHEEL, time: 0, dwExtraInfo: 0 } } };
        unsafe {
            SendInput(&[i], std::mem::size_of::<INPUT>() as i32);
        }
    } else {
        let (sx, sy) = scr(v, c, x, y);
        let wp = (((n * 120) as i16 as u16 as usize) << 16) as usize;
        post(v, windows::Win32::UI::WindowsAndMessaging::WM_MOUSEWHEEL, wp, sx, sy);
    }
}
/// A spot on the picture, clear of the bars, the arrows and the play button in the middle.
fn pic(c: &Ctx) -> (f32, f32) {
    (c.ui.w * 0.5 - 140.0, c.ui.h * 0.3)
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    if step == 1 {
        log(&format!("start ({})", if real() { "REAL mouse and wheel" } else { "hidden: posted window messages" }));
        return Some(1.0);
    }
    if !real() {
        v.t_bars(c.ui, true);
    }
    if c.ui.layout_dirty {
        c.ui.layout();
    }
    let ph = S.with(|s| s.borrow().ph);
    let name = v.t_cur_name();
    let vol = v.t_vol();
    let (spk, sl) = v.t_vol_spots(c.ui);
    let (px, py) = pic(c);
    let since = crate::anim::now() - S.with(|s| s.borrow().t_wheel);
    match ph {
        // ---- A: the speaker, then off it onto the picture
        0 => {
            if !v.t_player().map(|p| p.ready()).unwrap_or(false) || spk.is_none() {
                return Some(0.2);
            }
            v.t_volume(c, 0.5, false);
            S.with(|s| s.borrow_mut().name0 = name.clone());
            let (x, y) = spk.unwrap();
            at(v, c, x, y);
            next();
            Some(0.4)
        }
        1..=3 => {
            let (x, y) = spk.unwrap_or_default();
            at(v, c, x, y);
            wheel(v, c, x, y, 1);
            next();
            Some(0.05)
        }
        4 => {
            let n0 = S.with(|s| s.borrow().name0.clone());
            chk("3 steps on the speaker: the volume up 15 %", (vol - 0.65).abs() < 0.011, &format!("({:.0} %)", vol * 100.0));
            chk("... the same file", name == n0, &format!("({name})"));
            // the scroll goes on while the pointer slides off onto the picture
            at(v, c, px, py);
            wheel(v, c, px, py, 1);
            next();
            Some(0.03)
        }
        5 => {
            let n0 = S.with(|s| s.borrow().name0.clone());
            chk("a step still going on as the pointer slides off: does nothing (no volume, no switch)", (vol - 0.65).abs() < 0.011 && name == n0, &format!("({:.0} %, {name})", vol * 100.0));
            // the scroll goes on (0.1 s later, under the gap): still nothing
            wheel(v, c, px, py, 1);
            next();
            Some(0.1)
        }

        6 if S.with(|s| s.borrow().t_wheel) > 0.0 && since < 0.2 => {
            let n0 = S.with(|s| s.borrow().name0.clone());
            chk("... the next step of that scroll (0.1 s later): nothing either", (vol - 0.65).abs() < 0.011 && name == n0, &format!("({:.0} %, {name})", vol * 100.0));
            S.with(|s| s.borrow_mut().t_wheel = crate::anim::now() - 0.1);
            Some(0.3)
        }
        6 => {
            let pop = v.t_vol_pop_rect(c.ui).is_some();
            log(&format!("{since:.2} s after the last volume step, the pointer on the picture; the volume number {}", if pop { "still showing" } else { "gone" }));
            S.with(|s| s.borrow_mut().vol = vol);
            wheel(v, c, px, py, 1);
            next();
            Some(0.15)
        }
        7 => {
            let n0 = S.with(|s| s.borrow().name0.clone());
            let v0 = S.with(|s| s.borrow().vol);
            chk("off the volume, a new scroll switches at once (wheel up = the previous file)", name != n0 && name == "a60.mp4", &format!("({n0} -> {name}, {since:.2} s after the step)"));
            chk("... and leaves the volume alone", (vol - v0).abs() < 0.001, &format!("({:.0} %)", vol * 100.0));
            next();
            Some(0.3)
        }
        // ---- B: the volume slider (the UI takes its wheel), then off it
        8 => {
            if !v.t_player().map(|p| p.ready()).unwrap_or(false) || sl.is_none() {
                return Some(0.2);
            }
            S.with(|s| s.borrow_mut().name0 = name.clone());
            let (x, y) = sl.unwrap();
            at(v, c, x, y);
            next();
            Some(0.4)
        }
        9 | 10 => {
            let (x, y) = sl.unwrap_or_default();
            at(v, c, x, y);
            wheel(v, c, x, y, 1);
            next();
            Some(0.05)
        }
        11 => {
            S.with(|s| s.borrow_mut().vol = vol);
            at(v, c, px, py);
            wheel(v, c, px, py, -1);
            next();
            Some(0.03)
        }
        12 => {
            let n0 = S.with(|s| s.borrow().name0.clone());
            let v0 = S.with(|s| s.borrow().vol);
            chk("the slider: a step still going on off it does nothing", (vol - v0).abs() < 0.011 && name == n0, &format!("({:.0} -> {:.0} %, {name})", v0 * 100.0, vol * 100.0));
            next();
            Some(0.35)
        }
        13 => {
            S.with(|s| s.borrow_mut().vol = vol);
            wheel(v, c, px, py, -1);
            next();
            Some(0.15)
        }
        14 => {
            let n0 = S.with(|s| s.borrow().name0.clone());
            let v0 = S.with(|s| s.borrow().vol);
            chk("off the slider, a new scroll switches at once (wheel down = the next file)", name != n0 && name == "b120.mp4", &format!("({n0} -> {name})"));
            chk("... and leaves the volume alone", (vol - v0).abs() < 0.001, &format!("({:.0} %)", vol * 100.0));
            next();
            Some(0.3)
        }
        // ---- C: the volume number over the speaker counts as the volume (it sits right above it)
        15 => {
            if !v.t_player().map(|p| p.ready()).unwrap_or(false) || spk.is_none() {
                return Some(0.2);
            }
            S.with(|s| {
                let mut s = s.borrow_mut();
                s.name0 = name.clone();
                s.vol = vol;
            });
            let (x, y) = spk.unwrap();
            at(v, c, x, y);
            wheel(v, c, x, y, -1);
            next();
            Some(0.5)
        }
        16 => {
            match v.t_vol_pop_rect(c.ui) {
                Some(r) => {
                    at(v, c, r.cx(), r.cy());
                    wheel(v, c, r.cx(), r.cy(), -1);
                }
                None => chk("the volume number shows after a step", false, ""),
            }
            next();
            Some(0.15)
        }
        17 => {
            let n0 = S.with(|s| s.borrow().name0.clone());
            let v0 = S.with(|s| s.borrow().vol);
            chk("on the volume number (0.5 s later): the volume", (vol - (v0 - 0.10)).abs() < 0.011 && name == n0, &format!("({:.0} -> {:.0} %, {name})", v0 * 100.0, vol * 100.0));
            S.with(|s| s.borrow_mut().vol = vol);
            if let Some((x, y)) = spk {
                at(v, c, x, y);
            }
            next();
            Some(0.3)
        }
        // ---- D: a slow scroll ON the speaker (steps 0.4 s apart, longer than the gap): every step the volume
        18..=21 => {
            if let Some((x, y)) = spk {
                at(v, c, x, y);
                wheel(v, c, x, y, 1);
            }
            next();
            Some(0.4)
        }
        22 => {
            let n0 = S.with(|s| s.borrow().name0.clone());
            let v0 = S.with(|s| s.borrow().vol);
            chk("a slow scroll on the speaker (0.4 s a step): every step the volume", (vol - (v0 + 0.20)).abs() < 0.011 && name == n0, &format!("({:.0} -> {:.0} %, {name})", v0 * 100.0, vol * 100.0));
            if let Some(p) = v.t_player() {
                p.set_playing(true);
            }
            next();
            Some(1.5)
        }
        // ---- E: the video playing: 1.5 s without the wheel, then 1.5 s of a fast scroll on the speaker (a step every
        // window step, ~28 ms, up and down so the volume stays in range), then the same scroll sliding off
        23 | 25 | 27 => {
            let st = v.t_player().map(|p| p.stats()).unwrap_or_default();
            S.with(|s| {
                let mut s = s.borrow_mut();
                s.m0 = (crate::anim::now(), st.0, st.1, st.2);
                s.d0 = (c.ui.draws.0, c.ui.draws.1, c.ui.draws.2, c.ui.frame_no as u64);
                s.last_step = crate::anim::now();
                s.worst_step = 0.0;
            });
            c.ui.draws_whole.clear();
            next();
            Some(0.0)
        }
        24 | 26 | 28 => {
            let now = crate::anim::now();
            let (t0, gap) = S.with(|s| {
                let mut s = s.borrow_mut();
                let g = now - s.last_step;
                s.last_step = now;
                s.worst_step = s.worst_step.max(g);
                (s.m0.0, g)
            });
            let _ = gap;
            if now - t0 < 1.5 {
                if ph == 26 {
                    if let Some((x, y)) = spk {
                        at(v, c, x, y);
                        wheel(v, c, x, y, if step % 2 == 0 { 1 } else { -1 });
                    }
                } else if ph == 28 {
                    // on the speaker for the first 0.3 s, then the pointer slides off onto the picture, still scrolling
                    let (x, y) = if now - t0 < 0.3 { spk.unwrap_or((px, py)) } else { (px, py) };
                    at(v, c, x, y);
                    wheel(v, c, x, y, if step % 2 == 0 { 1 } else { -1 });
                }
                return Some(0.0);
            }
            let st = v.t_player().map(|p| p.stats()).unwrap_or_default();
            let (m0, worst) = S.with(|s| (s.borrow().m0, s.borrow().worst_step));
            let secs = (now - m0.0).max(0.01);
            let (pres, skip, late) = ((st.0 - m0.1) as f64 / secs, (st.1 - m0.2) as f64 / secs, (st.2 - m0.3) as f64 / secs);
            let what = match ph { 24 => "no wheel", 26 => "a fast scroll on the speaker", _ => "a fast scroll sliding off the speaker" };
            log(&format!("the video with {what}: {pres:.1} pictures/s shown, {skip:.1}/s dropped, {late:.1}/s late; the longest window step {:.0} ms; {}", worst * 1000.0, name));
            let d0 = S.with(|s| s.borrow().d0);
            let mut whole: Vec<(String, usize)> = Vec::new();
            for n in &c.ui.draws_whole {
                match whole.iter_mut().find(|w| &w.0 == n) {
                    Some(w) => w.1 += 1,
                    None => whole.push((n.clone(), 1)),
                }
            }
            log(&format!("... the window drew per second: {:.1} frames, the base {:.1} times, {:.1} whole layers ({}), {:.1} parts of layers", (c.ui.frame_no as u64 - d0.3) as f64 / secs, (c.ui.draws.0 - d0.0) as f64 / secs, (c.ui.draws.1 - d0.1) as f64 / secs, whole.iter().map(|(n, k)| format!("{n}: {k}")).collect::<Vec<_>>().join(", "), (c.ui.draws.2 - d0.2) as f64 / secs));
            if ph == 24 {
                S.with(|s| s.borrow_mut().base = (pres, skip, late));
            } else {
                let b = S.with(|s| s.borrow().base);
                chk(&format!("with {what}: no more pictures dropped or late than without the wheel"), skip <= b.1 + 1.0 && late <= b.2 + 1.0 && pres >= b.0 - 2.0, &format!("({pres:.1}/{skip:.1}/{late:.1} vs {:.1}/{:.1}/{:.1})", b.0, b.1, b.2));
                chk(&format!("with {what}: the window never stalls (every step under 80 ms)"), worst < 0.08, &format!("({:.0} ms)", worst * 1000.0));
            }
            if ph == 28 {
                let n0 = S.with(|s| s.borrow().name0.clone());
                chk("sliding off while scrolling: no file switched", name == n0, &format!("({name})"));
            }
            next();
            Some(0.4)
        }
        // ---- F: paused; a scroll on the volume slider slides UP off it, across the time bar, onto the picture (the
        // time bar is right above the volume): the place in the video must not move, the file must not change
        29 => {
            if let Some(p) = v.t_player() {
                p.set_playing(false);
            }
            S.with(|s| {
                let mut s = s.borrow_mut();
                s.name0 = name.clone();
                s.vol = vol;
            });
            next();
            Some(0.5)
        }
        30 => {
            let pos = v.t_player().map(|p| p.position()).unwrap_or(0.0);
            S.with(|s| s.borrow_mut().base.0 = pos);
            let (Some((x, y)), Some(sk)) = (sl, v.t_seek_rect(c.ui)) else {
                chk("the volume slider and the time bar show", false, "");
                next();
                return Some(0.1);
            };
            log(&format!("the slider at {x:.0},{y:.0}; the time bar {:.0},{:.0} {:.0}x{:.0}", sk.x, sk.y, sk.w, sk.h));
            S.with(|s| s.borrow_mut().m0 = (crate::anim::now(), 0, 0, 0));
            at(v, c, x, y);
            next();
            Some(0.3)
        }
        31 => {
            // a step every window step (~28 ms): 2 on the slider, then the pointer rises 6 DIPs a step, over the time
            // bar and on up onto the picture
            let k = S.with(|s| {
                let mut s = s.borrow_mut();
                s.m0.1 += 1;
                s.m0.1
            });
            let (x, y0) = sl.unwrap_or_default();
            let y = if k <= 2 { y0 } else { y0 - 6.0 * (k - 2) as f32 };
            // (paused: any change of the place between two steps is a jump; the clip loops, so the place at the end
            // alone could land where it began)
            let pos = v.t_player().map(|p| p.position()).unwrap_or(0.0);
            let top = v.t_vol_slider_rect(c.ui).map(|r| r.y).unwrap_or(0.0);
            S.with(|s| {
                let mut s = s.borrow_mut();
                if k > 1 {
                    s.worst_step = s.worst_step.max((pos - s.base.1).abs());
                } else {
                    s.worst_step = 0.0;
                    s.base.2 = -1.0;
                }
                s.base.1 = pos;
                // the volume as the pointer has left the slider (every step on it taken by now)
                if y < top && s.base.2 < 0.0 {
                    s.base.2 = vol as f64;
                }
            });
            at(v, c, x, y);
            wheel(v, c, x, y, 1);
            if y < y0 - 70.0 {
                next();
                return Some(0.1);
            }
            Some(0.0)
        }
        32 => {
            let p0 = S.with(|s| s.borrow().base.0);
            let pos = v.t_player().map(|p| p.position()).unwrap_or(0.0);
            let n0 = S.with(|s| s.borrow().name0.clone());
            let v0 = S.with(|s| s.borrow().vol);
            let (jump, v_off) = S.with(|s| (s.borrow().worst_step, s.borrow().base.2 as f32));
            chk("a scroll sliding up off the volume across the time bar: the video never jumps", jump < 0.3 && (pos - p0).abs() < 0.3, &format!("(the biggest jump {jump:.2} s; {p0:.2} -> {pos:.2} s)"));
            chk("... no file switched", name == n0, &format!("({name})"));
            chk("... the volume changed only on the slider", vol > v0 && (vol - v_off).abs() < 0.011, &format!("({:.0} -> {:.0} % on the slider, {:.0} % at the end)", v0 * 100.0, v_off * 100.0, vol * 100.0));
            next();
            Some(0.5)
        }
        // ---- F (phase 4c chat 2): the wheel over a skip button changes its seconds, never the file
        33 => {
            let b = v.t_skip_btns(c.ui);
            let Some((r, _)) = b.first().cloned() else {
                chk("F: the skip back button is there", false, "");
                S.with(|s| s.borrow_mut().ph = 37);
                return Some(0.2);
            };
            at(v, c, r.cx(), r.cy());
            S.with(|s| {
                let mut s = s.borrow_mut();
                s.name0 = name.clone();
                s.base.0 = v.t_skip_secs().0 as f64;
            });
            next();
            Some(0.9) // (a pause: the scroll before is over)
        }
        34 => {
            let r = v.t_skip_btns(c.ui).first().map(|x| x.0);
            if let Some(r) = r {
                at(v, c, r.cx(), r.cy());
                wheel(v, c, r.cx(), r.cy(), 1);
            }
            next();
            Some(0.4)
        }
        35 => {
            let (b0, n0) = S.with(|s| (s.borrow().base.0 as u32, s.borrow().name0.clone()));
            let now_b = v.t_skip_secs().0;
            let label = v.t_skip_btns(c.ui).first().map(|x| x.1.clone()).unwrap_or_default();
            chk("F: a real wheel step up on skip back: more seconds, the button shows it", now_b > b0 && label == now_b.to_string(), &format!("({b0} -> {now_b} s, the button says {label})"));
            chk("F: ... no file switched", name == n0, &format!("({name})"));
            if let Some(r) = v.t_skip_btns(c.ui).first().map(|x| x.0) {
                wheel(v, c, r.cx(), r.cy(), -1);
            }
            next();
            Some(0.4)
        }
        36 => {
            let (b0, n0) = S.with(|s| (s.borrow().base.0 as u32, s.borrow().name0.clone()));
            chk("F: a step down: back where it was", v.t_skip_secs().0 == b0 && name == n0, &format!("({} s, {name})", v.t_skip_secs().0));
            next();
            Some(0.2)
        }
        37 => {
            let bad = S.with(|s| s.borrow().bad);
            log(&format!("end: {}", if bad == 0 { "all ok".to_string() } else { format!("{bad} FAILED") }));
            util::log("test wheelvol end");
            c.acts.push(Act::Close);
            Some(30.0)
        }
        _ => Some(1.0),
    }
}
