// `--test trimplay` (phase 4b chat 3, 5 Dec 2026): the trim bar while the video PLAYS and while a handle is dragged,
// and nothing ever over the trim bar.
//
// Real-screen round report: in trim mode the video didn't play: the sound was heard but the picture stayed on one
// frame. The editor test never played inside the trim bar, and hidden windows are cloaked (DWM doesn't compose
// them), so a hidden run can only count the pictures the player hands to its swap chain. With `--show` (visible, the
// real screen: tests\visible-editor.sh) the picture is read from the SCREEN: a band of the window's video area above
// the trim bar, 20 times a second; each read that differs from the one before is a change. A playing 60 fps clip must
// change in most reads.
//   1. Play selection (the strip's play button) 2.5 s        2. Space 2 s (after a pause)
//   3. a handle dragged slowly across 1.5 s (the picture follows the handle)
//   4. a click on the strip, then Space (plays from there)
//   5. nothing over the trim bar after: a double-click on the video (must not open the mini player), the mini player's
//      action, Settings opened and closed, the window made narrow and wide again, F (full screen leaves trimming:
//      allowed), and the trim bar again.
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, App, Ctx};
use std::cell::RefCell;

#[derive(Default)]
struct St {
    ph: u32,
    t0: f64,
    bad: u32,
    // per measured part: (reads, changed reads, presented at start, position at start)
    reads: u32,
    changed: u32,
    last: Vec<u8>,
    pres0: u64,
    pos0: f64,
    step: u32,
    shots: bool,
    last_x: f32,
    p0: f64,
    b0: f64,
    sub: u32,
    zshot: bool,
    /// ticks a handle was zoomed in while it was moving (round 3: must be none)
    zoom_moving: u32,
    /// the crawl's start (time, pointer x) and its steps (round 3: by the clock, not by an assumed 16 ms a step)
    crawl0: Option<(f64, f32)>,
    crawl_steps: u32,
}

thread_local! {
    static S: RefCell<St> = RefCell::new(St::default());
}

fn log(s: &str) {
    util::log(&format!("test trimplay: {s}"));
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
        s.step = 0;
    });
}
fn since() -> f64 {
    S.with(|s| crate::anim::now() - s.borrow().t0)
}
fn visible() -> bool {
    util::flag("--show")
}

/// The video area above the trim bar, on the screen (a band in the middle), as raw pixels.
fn video_band(v: &Viewer, c: &Ctx) -> Vec<u8> {
    let h = windows::Win32::Foundation::HWND(v.t_hwnd() as _);
    let r = crate::vtest_behind::client(h);
    let s = c.ui.scale;
    let bar_top = v.t_trim_ids().and_then(|ids| ids.into_iter().find(|(n, _)| n == "bar")).map(|(_, id)| c.ui.n(id).rect.y).unwrap_or(c.ui.h * 0.7);
    let (w, ht) = (r.right - r.left, r.bottom - r.top);
    let y0 = r.top + (ht as f32 * 0.2) as i32;
    let y1 = r.top + ((bar_top * s) as i32 - 16).max((ht as f32 * 0.3) as i32);
    let x0 = r.left + w / 4;
    crate::vtest_behind::screen_px(x0, y0, (w / 2).max(8), (y1 - y0).max(8))
}

/// Mean step between two reads (0 = identical).
fn diff(a: &[u8], b: &[u8]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 255.0;
    }
    let mut sum = 0u64;
    let mut n = 0u64;
    for i in (0..a.len()).step_by(4 * 7) {
        sum += (a[i] as i32 - b[i] as i32).unsigned_abs() as u64 + (a[i + 1] as i32 - b[i + 1] as i32).unsigned_abs() as u64;
        n += 2;
    }
    sum as f64 / n.max(1) as f64
}

/// `--real-pointer` (visible runs): presses, moves and double-clicks go through Windows as real mouse input
/// (SendInput at the window's place on the screen); else straight to the viewer.
fn real() -> bool {
    visible() && util::flag("--real-pointer")
}
fn scr(v: &Viewer, c: &Ctx, x: f32, y: f32) -> (i32, i32) {
    let r = crate::vtest_behind::client(windows::Win32::Foundation::HWND(v.t_hwnd() as _));
    (r.left + ((x * c.ui.scale).round() as i32 + c.ui.origin_px.0), r.top + ((y * c.ui.scale).round() as i32 + c.ui.origin_px.1))
}
/// Hidden: the mouse as window messages, so a press takes the window's own way (window.rs decides who gets it: the
/// UI or drag_begin). Calling drag_begin directly hid that the trim bar's panel took every press (6 Dec 2026).
/// `--direct-pointer`: the old direct calls.
fn post(v: &Viewer, c: &Ctx, msg: u32, wp: usize, x: f32, y: f32) {
    use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
    let (px, py) = (((x * c.ui.scale).round() as i32 + c.ui.origin_px.0), ((y * c.ui.scale).round() as i32 + c.ui.origin_px.1));
    let lp = ((py as u32 & 0xffff) << 16 | (px as u32 & 0xffff)) as isize;
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(v.t_hwnd() as _)), msg, WPARAM(wp), LPARAM(lp));
    }
}
fn direct() -> bool {
    util::flag("--direct-pointer")
}
fn p_down(v: &mut Viewer, c: &mut Ctx, x: f32, y: f32) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    if real() {
        let (sx, sy) = scr(v, c, x, y);
        crate::vtest_behind::mouse(sx, sy, MOUSE_EVENT_FLAGS(0));
        crate::vtest_behind::mouse(sx, sy, MOUSEEVENTF_LEFTDOWN);
    } else if direct() {
        v.drag_begin(c, x, y, 1);
    } else {
        post(v, c, WM_MOUSEMOVE, 0, x, y);
        post(v, c, WM_LBUTTONDOWN, 1, x, y);
    }
}
fn p_move(v: &mut Viewer, c: &mut Ctx, x: f32, y: f32) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    if real() {
        let (sx, sy) = scr(v, c, x, y);
        crate::vtest_behind::mouse(sx, sy, MOUSE_EVENT_FLAGS(0));
    } else if direct() {
        v.drag_move(c, x, y);
    } else {
        post(v, c, windows::Win32::UI::WindowsAndMessaging::WM_MOUSEMOVE, 1, x, y);
    }
}
fn p_up(v: &mut Viewer, c: &mut Ctx, x: f32, y: f32) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    if real() {
        let (sx, sy) = scr(v, c, x, y);
        crate::vtest_behind::mouse(sx, sy, MOUSEEVENTF_LEFTUP);
    } else if direct() {
        v.drag_end(c, x, y);
    } else {
        post(v, c, windows::Win32::UI::WindowsAndMessaging::WM_LBUTTONUP, 0, x, y);
    }
}
fn p_double(v: &mut Viewer, c: &mut Ctx, x: f32, y: f32) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    if real() {
        let (sx, sy) = scr(v, c, x, y);
        crate::vtest_behind::mouse(sx, sy, MOUSE_EVENT_FLAGS(0));
        for f in [MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP] {
            crate::vtest_behind::mouse(sx, sy, f);
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
    } else if direct() {
        v.drag_begin(c, x, y, 1);
        v.drag_end(c, x, y);
        v.drag_begin(c, x, y, 2);
        v.drag_end(c, x, y);
    } else {
        use windows::Win32::UI::WindowsAndMessaging::*;
        post(v, c, WM_MOUSEMOVE, 0, x, y);
        post(v, c, WM_LBUTTONDOWN, 1, x, y);
        post(v, c, WM_LBUTTONUP, 0, x, y);
        post(v, c, WM_LBUTTONDBLCLK, 1, x, y);
        post(v, c, WM_LBUTTONUP, 0, x, y);
    }
}

fn presented(v: &Viewer) -> u64 {
    v.t_player().map(|p| p.stats().0).unwrap_or(0)
}
fn pos(v: &Viewer) -> f64 {
    v.t_player().map(|p| p.position()).unwrap_or(0.0)
}

fn measure_start(v: &Viewer, c: &Ctx) {
    let band = if visible() { video_band(v, c) } else { Vec::new() };
    let (p, t) = (presented(v), pos(v));
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.reads = 0;
        s.changed = 0;
        s.last = band;
        s.pres0 = p;
        s.pos0 = t;
        // (the part's time starts here, not at the phase's start)
        s.t0 = crate::anim::now();
    });
}
fn measure(v: &Viewer, c: &Ctx) {
    if !visible() {
        return;
    }
    let band = video_band(v, c);
    S.with(|s| {
        let mut s = s.borrow_mut();
        let d = diff(&band, &s.last);
        s.reads += 1;
        if d > 0.6 {
            s.changed += 1;
        }
        s.last = band;
    });
}
/// Judges a part: the player handed on pictures (hidden too) and, on the real screen, the picture changed.
fn judge(v: &Viewer, what: &str, min_pics: u64, min_share: f64) {
    let (reads, changed, p0, t0) = S.with(|s| {
        let s = s.borrow();
        (s.reads, s.changed, s.pres0, s.pos0)
    });
    let pics = presented(v).saturating_sub(p0);
    let moved = pos(v) - t0;
    chk(&format!("{what}: the player shows new pictures"), pics >= min_pics, &format!("({pics} pictures, position {t0:.2} -> {:.2})", t0 + moved));
    if visible() {
        let share = if reads > 0 { changed as f64 / reads as f64 } else { 0.0 };
        chk(&format!("{what}: the picture changes ON SCREEN"), reads >= 10 && share >= min_share, &format!("({changed} of {reads} screen reads changed)"));
    }
}

/// Every shown thing that is not part of the trim bar but lies over it (names; empty = clear).
/// The picture's place (where the video is shown) ends above the trim bar.
pub(crate) fn fits_above(v: &Viewer, c: &Ctx) -> (bool, String) {
    let Some(ids) = v.t_trim_ids() else { return (false, "(no trim bar)".into()) };
    let Some(bar) = ids.iter().find(|(n, _)| n == "bar").map(|x| x.1) else { return (false, "(no bar)".into()) };
    let top = c.ui.n(bar).rect.y;
    match c.ui.image_place.map(|p| p.0) {
        Some(r) => (r.b() <= top + 1.0 && r.h >= 100.0, format!("(picture {:.0}..{:.0}, bar top {:.0})", r.y, r.b(), top)),
        None => (false, "(no picture place)".into()),
    }
}

fn over_bar(v: &Viewer, c: &Ctx) -> Vec<String> {
    let Some(ids) = v.t_trim_ids() else { return vec!["(no trim bar)".into()] };
    let Some(bar) = ids.iter().find(|(n, _)| n == "bar").map(|x| x.1) else { return vec![] };
    let ui = &c.ui;
    let br = ui.n(bar).rect;
    let (bx0, by0, bx1, by1) = (br.x + 3.0, br.y + 3.0, br.r() - 3.0, br.b() - 3.0);
    let mut out = Vec::new();
    for id in 0..ui.nodes.len() {
        if !ui.alive(id) || id == ui.root || !ui.shown_all(id) || ui.within(id, bar) || ui.within(bar, id) {
            continue;
        }
        let n = ui.n(id);
        let mut r = n.rect;
        // (rows of a scroll area are cut at its edges)
        let mut p = n.parent;
        while let Some(q) = p {
            if matches!(ui.n(q).kind, crate::ui::Kind::Scroll(_)) {
                r = r.intersect(&ui.n(q).rect);
            }
            p = ui.n(q).parent;
        }
        if r.w < 1.0 || r.h < 1.0 {
            continue;
        }
        // (the picture itself and window-sized holders are under everything)
        if r.w >= ui.w * 0.9 && r.h >= ui.h * 0.5 {
            continue;
        }
        let painted = match &n.kind {
            crate::ui::Kind::Button { .. } | crate::ui::Kind::Slider { .. } | crate::ui::Kind::Label { .. } | crate::ui::Kind::Image { .. } => true,
            crate::ui::Kind::Panel { fill, .. } => *fill != crate::ui::Fill::None,
            _ => false,
        };
        if !painted {
            continue;
        }
        if r.x < bx1 && r.r() > bx0 && r.y < by1 && r.b() > by0 {
            out.push(if n.name.is_empty() { format!("#{id}") } else { n.name.clone() });
        }
    }
    out
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    if step == 1 {
        S.with(|s| s.borrow_mut().t0 = crate::anim::now());
        log(&format!("start ({})", if visible() { "on the real screen" } else { "hidden: screen reads skipped" }));
        return Some(1.0);
    }
    let st = S.with(|s| {
        let mut s = s.borrow_mut();
        s.step += 1;
        s.step
    });
    match ph() {
        0 => {
            if v.t_video_ready().is_none() {
                return if since() > 15.0 { end(c, "the video never got ready") } else { Some(0.2) };
            }
            if let Some(p) = v.t_player() {
                p.set_playing(false);
            }
            v.t_do(c, "trim");
            chk("the trim bar opens", v.t_trim().is_some(), "");
            next();
            Some(1.2)
        }
        // (a picture of the bar for the side-by-side with 1.32.1; then the handles in from the ends)
        1 if st == 1 && util::flag("--trim-shots") && !S.with(|s| s.borrow().shots) => {
            crate::vtest::shot(c, &format!("trim_{}", c.ui.w as i32));
            v.t_trim_set(c, 3.0, 14.0);
            S.with(|s| s.borrow_mut().step = 100);
            Some(0.6)
        }
        1 if st == 101 => {
            crate::vtest::shot(c, &format!("trim_{}_part", c.ui.w as i32));
            S.with(|s| {
                let mut s = s.borrow_mut();
                s.step = 0;
                s.shots = true;
            });
            Some(0.6)
        }
        // 1. Play selection
        1 => {
            if st == 1 {
                // the fault of 5 Dec: the video's place was a filmstrip tile (75 x 44), the viewer showed a still
                let place = c.ui.image_place.map(|p| p.0);
                chk("the video stays in the viewer (not in a filmstrip picture)", place.map(|r| r.w >= c.ui.w * 0.5 || r.h >= c.ui.h * 0.5).unwrap_or(false), &format!("({place:?})"));
                v.t_trim_set(c, 1.0, 12.0);
                v.t_trim_click(c, "play");
                measure_start(v, c);
                return Some(0.05);
            }
            measure(v, c);
            if st == 30 && util::flag("--trim-shots") {
                // (the playhead moved by bar-only redraws: no ghost of it may be left)
                crate::vtest::shot(c, &format!("trim_{}_playing", c.ui.w as i32));
            }
            if since() < 2.5 {
                return Some(0.05);
            }
            judge(v, "Play selection", 100, 0.6);
            chk("Play selection plays", v.t_player().map(|p| p.playing()).unwrap_or(false), "");
            v.t_key(c, VK_SPACE.0, false, false); // pause
            next();
            Some(0.5)
        }
        // 2. Space
        2 => {
            if st == 1 {
                v.t_key(c, VK_SPACE.0, false, false);
                measure_start(v, c);
                return Some(0.05);
            }
            measure(v, c);
            if since() < 2.0 {
                return Some(0.05);
            }
            judge(v, "Space", 80, 0.6);
            v.t_key(c, VK_SPACE.0, false, false); // pause
            next();
            Some(0.5)
        }
        // 3. a handle dragged slowly (the end handle from 12 s down to 5 s over 1.5 s), then held still: ONE zoom
        //    level, then moved a little (single frames: the picture still follows), then let go
        3 => {
            let Some((_, y, _, _, _)) = v.t_trim_geo(c.ui, 0.0) else { return end(c, "no strip") };
            if st == 1 {
                let x = v.t_trim_geo(c.ui, 12.0).map(|g| g.4).unwrap_or(0.0);
                p_down(v, c, x, y);
                measure_start(v, c);
                S.with(|s| {
                    let mut s = s.borrow_mut();
                    s.last_x = x;
                    s.p0 = crate::anim::now();
                    s.sub = 0;
                });
                return Some(0.05);
            }
            let (t, sub, x0) = S.with(|s| {
                let s = s.borrow();
                (crate::anim::now() - s.p0, s.sub, s.last_x)
            });
            let set_sub = |k: u32| S.with(|s| s.borrow_mut().sub = k);
            match sub {
                // the drag (the handle's middle under the pointer: 6 DIPs right of its time)
                0 if t < 1.5 => {
                    let x = v.t_trim_geo(c.ui, 12.0 - 7.0 * t / 1.5).map(|g| g.0).unwrap_or(0.0) + 7.0;
                    p_move(v, c, x, y);
                    S.with(|s| s.borrow_mut().last_x = x);
                    if v.t_trim().map(|x| x.4).unwrap_or(0) != 0 {
                        S.with(|s| s.borrow_mut().zoom_moving += 1);
                    }
                    if st % 3 == 0 {
                        measure(v, c);
                    }
                    // (a real mouse reports ~60+ times a second)
                    Some(0.016)
                }
                0 => {
                    judge(v, "dragging a handle", 10, 0.4);
                    let b = v.t_trim().map(|x| x.1).unwrap_or(0.0);
                    chk("the end followed the pointer to ~5 s", (b - 5.0).abs() < 0.5, &format!("({b:.2})"));
                    set_sub(5);
                    Some(0.05)
                }
                // (round 3, 6 Dec 2026: never while the handle moves, even slowly) a crawl: 10 DIPs a second for 1.6 s,
                // a step every ~60 ms: never zoomed in
                5 if t < 3.1 => {
                    let now = crate::anim::now();
                    let (t0, cx) = S.with(|s| *s.borrow_mut().crawl0.get_or_insert((now, x0)));
                    let x = cx - 10.0 * (now - t0) as f32;
                    S.with(|s| s.borrow_mut().crawl_steps += 1);
                    p_move(v, c, x, y);
                    S.with(|s| s.borrow_mut().last_x = x);
                    if v.t_trim().map(|x| x.4).unwrap_or(0) != 0 {
                        S.with(|s| s.borrow_mut().zoom_moving += 1);
                    }
                    Some(0.016)
                }
                5 => {
                    let (n, steps, c0) = S.with(|s| {
                        let s = s.borrow();
                        (s.zoom_moving, s.crawl_steps, s.crawl0)
                    });
                    let moved = c0.map(|(_, cx)| cx - x0).unwrap_or(0.0);
                    log(&format!("the crawl: {moved:.1} DIPs in {steps} steps"));
                    chk("a handle moving (fast or at 10 DIPs a second): never zoomed in", n == 0, &format!("({n} ticks zoomed while moving)"));
                    set_sub(1);
                    Some(0.05)
                }
                // held still 1 s: zoomed in once, never further
                1 if t < 4.2 => {
                    if st % 5 == 0 {
                        let tr = v.t_trim().unwrap_or_default();
                        log(&format!("held still {:.1} s: level {}, {:.3} s shown", t - 3.1, tr.4, tr.3));
                    }
                    if t > 3.9 && util::flag("--trim-shots") && !S.with(|s| s.borrow().zshot) {
                        S.with(|s| s.borrow_mut().zshot = true);
                        crate::vtest::shot(c, &format!("trim_{}_zoomed", c.ui.w as i32));
                    }
                    Some(0.05)
                }
                1 => {
                    let tr = v.t_trim().unwrap_or_default();
                    let fine = v.t_trim_geo(c.ui, 0.0).map(|g| g.2).unwrap_or(0.0);
                    chk("held still: zoomed in ONCE, to single frames", tr.4 == 1 && (tr.3 - fine).abs() < fine * 0.05, &format!("(level {}, {:.3} s shown, one level = {fine:.3} s)", tr.4, tr.3));
                    S.with(|s| s.borrow_mut().b0 = tr.1);
                    measure_start(v, c);
                    set_sub(2);
                    Some(0.05)
                }
                // a slow move left over 1 s, 48 DIPs (4 pictures at 12 DIPs each): still zoomed, the picture follows
                2 if t < 5.3 => {
                    let x = x0 - 48.0 * (((t - 4.25) as f32).clamp(0.0, 1.0));
                    p_move(v, c, x, y);
                    if util::flag("--trim-debug") {
                        let tr = v.t_trim().unwrap_or_default();
                        log(&format!("zoomed move: pointer {x:.1} -> end {:.4}, shown from {:.4} ({:.3} s)", tr.1, tr.2, tr.3));
                    }
                    measure(v, c);
                    Some(0.08)
                }
                _ => {
                    let tr = v.t_trim().unwrap_or_default();
                    let (b0, fl) = (S.with(|s| s.borrow().b0), v.t_trim_geo(c.ui, 0.0).map(|g| g.3).unwrap_or(1.0 / 60.0));
                    let frames = (b0 - tr.1) / fl;
                    chk("a slow move while zoomed: still one level, the end 4 pictures back (12 DIPs each)", tr.4 == 1 && (frames - 4.0).abs() <= 1.01, &format!("(level {}, end {b0:.4} -> {:.4} = {frames:.2} pictures)", tr.4, tr.1));
                    judge(v, "single frames under the handle", 3, 0.15);
                    p_up(v, c, x0 - 48.0, y);
                    next();
                    Some(0.5)
                }
            }
        }
        // 4. a click on the strip, then Space
        4 => {
            if st == 1 {
                let tr = v.t_trim().unwrap_or_default();
                chk("let go: the whole video again", tr.4 == 0 && tr.3 > 19.0, &format!("(level {}, {:.2} s shown)", tr.4, tr.3));
                let Some((x, y, _, _, _)) = v.t_trim_geo(c.ui, 3.0) else { return end(c, "no strip") };
                p_down(v, c, x, y);
                p_up(v, c, x, y);
                return Some(0.4);
            }
            if st == 2 {
                let p = pos(v);
                chk("a click on the strip shows that moment", (p - 3.0).abs() < 0.3, &format!("({p:.2})"));
                v.t_key(c, VK_SPACE.0, false, false);
                measure_start(v, c);
                return Some(0.05);
            }
            measure(v, c);
            if since() < 2.0 {
                return Some(0.05);
            }
            judge(v, "click on the strip + Space", 80, 0.6);
            v.t_key(c, VK_SPACE.0, false, false);
            next();
            Some(0.3)
        }
        // 5. nothing over the trim bar
        5 => {
            let o = over_bar(v, c);
            chk("nothing over the trim bar", o.is_empty(), &format!("{o:?}"));
            // a double-click on the video
            let (mx, my) = (c.ui.w / 2.0, c.ui.h * 0.35);
            p_double(v, c, mx, my);
            next();
            Some(0.8)
        }
        6 => {
            chk("double-click while trimming: no mini player, still trimming", !v.vid_mini() && v.t_trim().is_some(), &format!("(mini {}, trimming {})", v.vid_mini(), v.t_trim().is_some()));
            let o = over_bar(v, c);
            chk("nothing over the trim bar after the double-click", o.is_empty(), &format!("{o:?}"));
            v.t_act(c, "mini");
            next();
            Some(0.8)
        }
        7 => {
            chk("the mini player's action while trimming: no mini player", !v.vid_mini() && v.t_trim().is_some(), "");
            let o = over_bar(v, c);
            chk("nothing over the trim bar after the mini player's action", o.is_empty(), &format!("{o:?}"));
            v.t_act(c, "settings");
            next();
            Some(0.8)
        }
        8 => {
            v.t_close_settings(c);
            next();
            Some(0.8)
        }
        9 => {
            let o = over_bar(v, c);
            chk("nothing over the trim bar after Settings", v.t_trim().is_some() && o.is_empty(), &format!("(trimming {}) {o:?}", v.t_trim().is_some()));
            resize(c, 500, 400);
            next();
            Some(0.8)
        }
        10 => {
            let o = over_bar(v, c);
            chk("nothing over the trim bar in a narrow window", o.is_empty(), &format!("{o:?}"));
            resize(c, 1100, 700);
            next();
            Some(0.8)
        }
        11 => {
            let o = over_bar(v, c);
            chk("nothing over the trim bar after widening", o.is_empty(), &format!("{o:?}"));
            v.t_act(c, "full");
            next();
            Some(1.0)
        }
        12 => {
            log(&format!("F: trimming {} (leaving is allowed)", v.t_trim().is_some()));
            v.t_act(c, "full");
            next();
            Some(1.0)
        }
        13 => {
            if v.t_trim().is_none() {
                v.t_do(c, "trim");
            }
            next();
            Some(0.8)
        }
        14 => {
            let o = over_bar(v, c);
            chk("nothing over the trim bar after full screen and back", v.t_trim().is_some() && o.is_empty(), &format!("{o:?}"));
            if visible() {
                grab_corners(v);
                let h = windows::Win32::Foundation::HWND(v.t_hwnd() as _);
                let r = crate::vtest_behind::client(h);
                crate::vtest_behind::save_rect(r.left, r.top, r.right - r.left, r.bottom - r.top, "trim_screen");
            }
            // a look change while trimming rebuilds the bars: the trim bar and the picture's fit must follow
            v.t_set_look(c, "Ink");
            next();
            Some(1.2)
        }
        15 | 16 => {
            let what = if ph() == 15 { "after a look change" } else { "after the look back" };
            let o = over_bar(v, c);
            chk(&format!("nothing over the trim bar {what}"), v.t_trim().is_some() && o.is_empty(), &format!("(trimming {}) {o:?}", v.t_trim().is_some()));
            let (ok, why) = fits_above(v, c);
            chk(&format!("the picture ends above the trim bar {what}"), ok, &why);
            if ph() == 15 {
                v.t_set_look(c, "Custom");
                next();
                return Some(1.2);
            }
            end(c, "done")
        }
        _ => end(c, "done"),
    }
}

fn resize(c: &mut Ctx, w: i32, h: i32) {
    c.acts.push(Act::Call(Box::new(move |hw| unsafe {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let _ = SetWindowPos(hw, None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    })));
}

/// On the real screen: the window's four corners (48 x 48, outside included) as BMPs: square, no triangle, no stairs.
fn grab_corners(v: &Viewer) {
    use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let h = windows::Win32::Foundation::HWND(v.t_hwnd() as _);
    let mut r = windows::Win32::Foundation::RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut r);
    }
    for (n, x, y) in [("tl", r.left - 16, r.top - 16), ("tr", r.right - 32, r.top - 16), ("bl", r.left - 16, r.bottom - 32), ("br", r.right - 32, r.bottom - 32)] {
        crate::vtest_behind::save_rect(x, y, 48, 48, &format!("corner_{n}"));
    }
}

fn end(c: &mut Ctx, why: &str) -> Option<f64> {
    let bad = S.with(|s| s.borrow().bad);
    log(&format!("end ({why}): {}", if bad == 0 { "all ok".to_string() } else { format!("{bad} FAILED") }));
    util::log("test trimplay end");
    c.acts.push(Act::Close);
    Some(30.0)
}
