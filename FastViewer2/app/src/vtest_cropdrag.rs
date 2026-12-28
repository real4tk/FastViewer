// `--test cropdrag` (round 7, 6 Dec 2026). Report (check of build 18:45, on a real screen):
// after the bottom-right corner was dragged slightly toward the top left, the handles went behind the window's edge,
// out of sight. Handles must always stay fully inside the window, at every crop position and window size, with
// a visible outline of the crop area, the part outside it dimmed, handles fully visible and easy to grab; tested
// with real mouse drags in every direction, from every corner and side.
// Why (round 6): the frame, the dim and the handles were drawn on the window's base, which is UNDER the video: on a
// video only the bits of the handles sticking out past the picture showed (the specks at the window's edges).
//
// Every handle (4 corners, 4 sides) is dragged in all 8 directions, a short way (40 DIPs) and far past the window
// (3000), from a frame inside the picture and from the whole picture, at 3 window sizes. The mouse is the window's
// own: pressed, moved in 6 steps and let go as Windows hands it over (window messages, hidden), or with
// `--real-mouse` the real pointer (SendInput; VISIBLE, only after the user said yes; with `--show`). After each drag:
//   E  the side(s) the handle holds followed the pointer (to the picture's edge / the smallest frame at most)
//   H  every handle lies fully inside the window, inside the frame and on the picture; a press where it is drawn
//      takes it (its zone) and is no window caption
//   V  (the window as the screen composes it, video included) every handle shows white, the frame's line shows,
//      and the picture outside the frame is dimmed (against the same spot with nothing cropped)
// Run on a bright video (tests\ratecase\vfr60.mp4: colour bars) and on a darker film clip (tests\cropcase\*.mp4).
// Pictures of the first drags at each size: `--out`\cd_<size>_<n>.png.
use crate::ui::HitKind;
use crate::util::{self, Rect};
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::cell::RefCell;

const SIZES: [(i32, i32); 4] = [(1100, 700), (640, 440), (1600, 1000), (480, 380)];
const DIRS: [(f32, f32); 8] = [(1.0, 0.0), (1.0, 1.0), (0.0, 1.0), (-1.0, 1.0), (-1.0, 0.0), (-1.0, -1.0), (0.0, -1.0), (1.0, -1.0)];
const MIN_PX: f32 = 24.0;

#[derive(Clone, Copy)]
struct Case {
    size: usize,
    inner: bool,
    grip: usize,
    dir: usize,
    far: bool,
}

#[derive(Default)]
struct St {
    started: bool,
    cases: Vec<Case>,
    i: usize,
    sub: u32,
    bad: u32,
    checks: u32,
    size_now: usize,
    sized: bool,
    /// the press and the pointer's end (DIPs), the frame and the picture before
    press: (f32, f32),
    to: (f32, f32),
    f0: Rect,
    p0: Rect,
    /// the composed window with nothing cropped (for the dim), its width and height
    base: Option<(Vec<u8>, i32, i32)>,
    shots: u32,
    fails_logged: u32,
}
thread_local! {
    static S: RefCell<St> = RefCell::new(St::default());
}
fn log(s: &str) {
    util::log(&format!("test cropdrag: {s}"));
}
fn chk(what: &str, ok: bool, d: &str) {
    let logged = S.with(|s| {
        let mut s = s.borrow_mut();
        s.checks += 1;
        if !ok {
            s.bad += 1;
            s.fails_logged += 1;
        }
        s.fails_logged
    });
    // (every failure is logged, up to 300 of them; passes are counted only)
    if !ok && logged <= 300 {
        log(&format!("{what}: FAILED {d}"));
    }
}
fn set_size(c: &mut Ctx, w: i32, h: i32) {
    c.acts.push(Act::Call(Box::new(move |hw| unsafe {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let _ = SetWindowPos(hw, None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    })));
}
fn real() -> bool {
    util::flag("--real-mouse")
}

/// The mouse at (x, y) DIPs of the window: "down", "move" (held) or "up".
fn mouse(v: &Viewer, c: &Ctx, what: &str, x: f32, y: f32) {
    use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::*;
    let (px, py) = (((x * c.ui.scale).round() as i32 + c.ui.origin_px.0), ((y * c.ui.scale).round() as i32 + c.ui.origin_px.1));
    let hwnd = HWND(v.t_hwnd() as _);
    if real() {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        let mut p = POINT { x: px, y: py };
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut p);
        }
        let f = match what {
            "down" => MOUSEEVENTF_LEFTDOWN,
            "up" => MOUSEEVENTF_LEFTUP,
            _ => MOUSE_EVENT_FLAGS(0),
        };
        crate::vtest_behind::mouse(p.x, p.y, f);
        return;
    }
    let lp = LPARAM((((py as i16 as u16 as isize) << 16) | (px as i16 as u16 as isize)) as isize);
    let (msg, wp) = match what {
        "down" => (WM_LBUTTONDOWN, 1),
        "move" => (WM_MOUSEMOVE, 1),
        _ => (WM_LBUTTONUP, 0),
    };
    unsafe {
        let _ = PostMessageW(Some(hwnd), msg, WPARAM(wp), lp);
    }
}

/// The place to press a handle: on its white part (a corner: the middle of its arm along the top / bottom line).
fn grip_spot(g: usize, r: Rect) -> (f32, f32) {
    match g {
        0 | 1 => (r.cx(), r.y + 2.0),
        2 | 3 => (r.cx(), r.b() - 2.0),
        _ => (r.cx(), r.cy()),
    }
}

/// The frame expected after a handle was dragged by (dx, dy): its side(s) moved, held by the picture's edges and the
/// smallest frame (any shape).
fn expected(g: usize, f: Rect, p: Rect, dx: f32, dy: f32) -> Rect {
    let (mut l, mut t, mut r, mut b) = (f.x, f.y, f.r(), f.b());
    let (gl, gt, gr, gb) = match g {
        0 => (true, true, false, false),
        1 => (false, true, true, false),
        2 => (false, false, true, true),
        3 => (true, false, false, true),
        4 => (false, true, false, false),
        5 => (false, false, true, false),
        6 => (false, false, false, true),
        _ => (true, false, false, false),
    };
    if gl {
        l = (l + dx).clamp(p.x, r - MIN_PX);
    }
    if gr {
        r = (r + dx).clamp(l + MIN_PX, p.r());
    }
    if gt {
        t = (t + dy).clamp(p.y, b - MIN_PX);
    }
    if gb {
        b = (b + dy).clamp(t + MIN_PX, p.b());
    }
    Rect::new(l, t, r - l, b - t)
}

fn px_at(g: &(Vec<u8>, i32, i32), x: i32, y: i32) -> Option<(u8, u8, u8)> {
    if x < 0 || y < 0 || x >= g.1 || y >= g.2 {
        return None;
    }
    let i = ((y * g.1 + x) * 4) as usize;
    Some((g.0[i + 2], g.0[i + 1], g.0[i]))
}
fn lum(c: (u8, u8, u8)) -> f32 {
    0.2126 * c.0 as f32 + 0.7152 * c.1 as f32 + 0.0722 * c.2 as f32
}

/// V: the composed window: the handles white, the frame's line light, the picture outside the frame dimmed.
fn visible(v: &Viewer, c: &mut Ctx, what: &str, f: Rect, p: Rect, grips: &[Rect]) {
    let Some(g) = util::grab_pixels(windows::Win32::Foundation::HWND(v.t_hwnd() as _)) else { return chk(&format!("V {what}"), false, "no grab") };
    let s = c.ui.scale;
    let at = |x: f32, y: f32| px_at(&g, (x * s).floor() as i32, (y * s).floor() as i32);
    for (i, r) in grips.iter().enumerate() {
        if r.w < 1.0 {
            continue;
        }
        // the middle of the white part (a corner: of its arm along the top / bottom line, 2 DIPs in)
        let (x, y) = grip_spot(i, *r);
        let px = at(x, y);
        let ok = px.map(|q| q.0.min(q.1).min(q.2) >= 215).unwrap_or(false);
        chk(&format!("V {what}: handle {i} shows white"), ok, &format!("at {x:.0},{y:.0} {px:?}"));
    }
    // the frame's left line, a quarter down (no handle there): light
    let ly = f.y + f.h * 0.25;
    if f.h > 60.0 {
        let best = (-2..=2).filter_map(|d| at(f.x + d as f32 * 0.5, ly)).map(|q| q.0.min(q.1).min(q.2)).max().unwrap_or(0);
        chk(&format!("V {what}: the frame's line shows"), best >= 190, &format!("brightest {best} at x {:.1}, y {ly:.0}", f.x));
    }
    // the dim: the middle of the biggest part of the picture outside the frame, against the same spot uncropped
    let parts = [Rect::new(p.x, p.y, p.w, f.y - p.y), Rect::new(p.x, f.b(), p.w, p.b() - f.b()), Rect::new(p.x, f.y, f.x - p.x, f.h), Rect::new(f.r(), f.y, p.r() - f.r(), f.h)];
    if let Some(d) = parts.iter().filter(|r| r.w >= 16.0 && r.h >= 16.0).max_by(|a, b| (a.w * a.h).partial_cmp(&(b.w * b.h)).unwrap()) {
        let base = S.with(|st| st.borrow().base.clone());
        if let Some(b) = base.filter(|b| b.1 == g.1 && b.2 == g.2) {
            // a few spots across it, the brightest uncropped one counts
            let mut best: Option<(f32, f32, f32, f32)> = None;
            for fx in [0.25f32, 0.5, 0.75] {
                for fy in [0.25f32, 0.5, 0.75] {
                    let (x, y) = (d.x + d.w * fx, d.y + d.h * fy);
                    let (xi, yi) = ((x * s).floor() as i32, (y * s).floor() as i32);
                    if let (Some(q0), Some(q1)) = (px_at(&b, xi, yi), px_at(&g, xi, yi)) {
                        if best.map(|bb| lum(q0) > bb.2).unwrap_or(true) {
                            best = Some((x, y, lum(q0), lum(q1)));
                        }
                    }
                }
            }
            if let Some((x, y, l0, l1)) = best.filter(|bb| bb.2 >= 40.0) {
                chk(&format!("V {what}: outside the frame dimmed"), l1 <= l0 * 0.6 + 6.0, &format!("at {x:.0},{y:.0}: {l0:.0} uncropped, {l1:.0} now"));
            }
        }
    }
    let n = S.with(|st| {
        let mut st = st.borrow_mut();
        st.shots += 1;
        st.shots
    });
    // (the first 40, and every one of the user's drag)
    if n <= 40 || what.contains("handle 2 dir 5 40") {
        let out = util::arg("--out").unwrap_or_else(|| ".".into());
        let _ = util::grab_window(windows::Win32::Foundation::HWND(v.t_hwnd() as _), &format!("{out}/cd_{n:02}_{}.png", what.replace([' ', ',', ':'], "_")));
    }
}

/// B (round 7): the crop bar inside the window, and nothing in it cut off (round 6 kept the width Crop opened with:
/// "Crop" and "Save" ran past a narrower window's edges).
fn bar_check(v: &Viewer, c: &mut Ctx) {
    if let Some(bar) = v.t_crop_bar() {
        if c.ui.layout_dirty {
            c.ui.layout();
        }
        let br = c.ui.n(bar).rect;
        let win = Rect::new(0.0, 0.0, c.ui.w, c.ui.h);
        chk(&format!("B the crop bar inside the {}x{} window", c.ui.w, c.ui.h), br.x >= 0.0 && br.r() <= win.r() && br.b() <= win.b(), &format!("{br:?}"));
        let kids: Vec<_> = c.ui.n(bar).children.clone();
        let mut row = Vec::new();
        for id in kids {
            let n = c.ui.n(id);
            if !n.shown {
                continue;
            }
            let r = n.rect;
            let text = match &n.kind {
                crate::ui::Kind::Button { label, .. } => format!("[{}]", if label.is_empty() { format!("{} icon", n.name) } else { label.clone() }),
                crate::ui::Kind::Label { text, .. } => text.clone(),
                _ => String::new(),
            };
            row.push(text.clone());
            // (a label may be cut only by the size label's own room: it fills what is left)
            let need = c.ui.measure(id, 1e4, 34.0).0;
            chk(&format!("B {}x{}: \"{text}\" whole in the bar", c.ui.w, c.ui.h), r.x >= br.x - 0.5 && r.r() <= br.r() + 0.5 && r.w + 0.5 >= need, &format!("{r:?} needs {need:.1}, bar {br:?}"));
        }
        log(&format!("bar {:.0} wide: {}", br.w, row.join(" ")));
    }
}

fn build_cases() -> Vec<Case> {
    let mut out = Vec::new();
    let sizes = if real() { 2 } else { SIZES.len() };
    for size in 0..sizes {
        for (inner, far) in [(true, false), (true, true), (false, false)] {
            for grip in 0..8 {
                for dir in 0..8 {
                    out.push(Case { size, inner, grip, dir, far });
                }
            }
        }
    }
    out
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    if step == 1 {
        log(&format!("start ({})", if real() { "the real mouse" } else { "window messages" }));
        return Some(1.0);
    }
    if v.t_video_ready().unwrap_or(0.0) <= 0.0 && v.t_crop().is_none() && !S.with(|s| s.borrow().started) {
        // (a photo: no video to wait for)
        if v.t_hwnd() == 0 {
            return Some(0.2);
        }
    }
    if !S.with(|s| s.borrow().started) {
        // (a still picture, for the dim's comparison with the uncropped one: the user's settings play a video at
        // once; the first visible run, 7 Dec, compared other scenes)
        if v.t_player().map(|p| p.playing()).unwrap_or(false) {
            v.t_toggle_play(c);
            log("paused the video");
            return Some(0.5);
        }
        if v.t_crop().is_none() {
            v.t_crop_toggle(c);
            return Some(0.3);
        }
        S.with(|s| {
            let mut s = s.borrow_mut();
            s.started = true;
            s.cases = build_cases();
            s.size_now = usize::MAX;
        });
        log(&format!("{} drags", S.with(|s| s.borrow().cases.len())));
    }
    let (i, sub, n) = S.with(|s| (s.borrow().i, s.borrow().sub, s.borrow().cases.len()));
    if i >= n {
        let (bad, checks) = S.with(|s| (s.borrow().bad, s.borrow().checks));
        log(&format!("end: {checks} checks, {bad} FAILED"));
        util::log("test cropdrag end");
        c.acts.push(Act::Close);
        return Some(30.0);
    }
    let k = S.with(|s| s.borrow().cases[i]);
    let next_sub = |n: u32| S.with(|s| s.borrow_mut().sub = n);
    let pause = if real() { 0.03 } else { 0.016 };
    match sub {
        0 => {
            // a new window size: set it, let the picture settle, take the uncropped picture for the dim
            let size_now = S.with(|s| s.borrow().size_now);
            if size_now != k.size {
                let sized = S.with(|s| s.borrow().sized);
                if !sized {
                    let (w, h) = SIZES[k.size];
                    set_size(c, w, h);
                    v.t_crop_set(c, [0.0, 0.0, 1.0, 1.0], 0);
                    S.with(|s| s.borrow_mut().sized = true);
                    return Some(1.0);
                }
                let g = util::grab_pixels(windows::Win32::Foundation::HWND(v.t_hwnd() as _));
                S.with(|s| {
                    let mut s = s.borrow_mut();
                    s.base = g;
                    s.size_now = k.size;
                    s.sized = false;
                });
                log(&format!("window {}x{} DIPs", c.ui.w, c.ui.h));
                bar_check(v, c);
            }
            let r = if k.inner { [0.15, 0.15, 0.7, 0.7] } else { [0.0, 0.0, 1.0, 1.0] };
            v.t_crop_set(c, r, 0);
            next_sub(1);
            Some(0.05)
        }
        1 => {
            let Some((f, g)) = v.t_crop_parts(&mut *c.ui) else { return Some(0.1) };
            let (_, _, p) = v.t_crop().unwrap();
            let r = g[k.grip];
            if r.w < 1.0 {
                log(&format!("handle {} not shown (frame {:.0}x{:.0}): skipped", k.grip, f.w, f.h));
                S.with(|s| {
                    let mut s = s.borrow_mut();
                    s.i += 1;
                    s.sub = 0;
                });
                return Some(0.01);
            }
            let (x, y) = grip_spot(k.grip, r);
            let d = if k.far { 3000.0 } else { 40.0 };
            let to = (x + DIRS[k.dir].0 * d, y + DIRS[k.dir].1 * d);
            // the press takes the handle drawn there
            let (z, _) = v.t_crop_zone(c.ui, x, y);
            chk(&format!("H the press on handle {} takes it", k.grip), z == format!("grip{}", k.grip), &format!("{z} at {x:.1},{y:.1}"));
            S.with(|s| {
                let mut s = s.borrow_mut();
                s.press = (x, y);
                s.to = to;
                s.f0 = f;
                s.p0 = p;
            });
            mouse(v, c, "move", x, y);
            mouse(v, c, "down", x, y);
            next_sub(2);
            Some(pause)
        }
        2..=7 => {
            let ((x0, y0), (x1, y1)) = S.with(|s| (s.borrow().press, s.borrow().to));
            let t = (sub - 1) as f32 / 6.0;
            mouse(v, c, "move", x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
            next_sub(sub + 1);
            Some(pause)
        }
        8 => {
            let (x1, y1) = S.with(|s| s.borrow().to);
            mouse(v, c, "up", x1, y1);
            next_sub(9);
            Some(pause * 2.0)
        }
        _ => {
            let (press, to, f0, p0) = S.with(|s| (s.borrow().press, s.borrow().to, s.borrow().f0, s.borrow().p0));
            let what = format!("{}x{} {} handle {} dir {} {}", SIZES[k.size].0, SIZES[k.size].1, if k.inner { "inner" } else { "whole" }, k.grip, k.dir, if k.far { "far" } else { "40" });
            let Some((f, g)) = v.t_crop_parts(&mut *c.ui) else { return Some(0.1) };
            let (_, _, p) = v.t_crop().unwrap();
            // E
            let e = expected(k.grip, f0, p0, to.0 - press.0, to.1 - press.1);
            let ok = (f.x - e.x).abs() <= 1.0 && (f.y - e.y).abs() <= 1.0 && (f.r() - e.r()).abs() <= 1.0 && (f.b() - e.b()).abs() <= 1.0;
            chk(&format!("E {what}: the frame followed the pointer"), ok, &format!("frame {:.1},{:.1} {:.1}x{:.1}, expected {:.1},{:.1} {:.1}x{:.1}", f.x, f.y, f.w, f.h, e.x, e.y, e.w, e.h));
            // H
            let win = Rect::new(0.0, 0.0, c.ui.w, c.ui.h);
            let inside = |a: &Rect, b: &Rect, e: f32| a.x >= b.x - e && a.y >= b.y - e && a.r() <= b.r() + e && a.b() <= b.b() + e;
            chk(&format!("H {what}: the frame on the picture"), inside(&f, &p, 0.6), &format!("frame {f:?} picture {p:?}"));
            for (j, r) in g.iter().enumerate() {
                if r.w < 1.0 {
                    continue;
                }
                chk(&format!("H {what}: handle {j} fully inside the window"), inside(r, &win, 0.0), &format!("{r:?} window {}x{}", c.ui.w, c.ui.h));
                chk(&format!("H {what}: handle {j} inside the frame"), inside(r, &f, 0.6), &format!("{r:?} frame {f:?}"));
                let (x, y) = grip_spot(j, *r);
                let (z, cur) = v.t_crop_zone(c.ui, x, y);
                chk(&format!("H {what}: handle {j} takes a press where it is drawn"), z == format!("grip{j}") && cur >= 3 && cur <= 6, &format!("{z} cursor {cur} at {x:.1},{y:.1}"));
                let hk = c.ui.hit_kind(x, y);
                chk(&format!("H {what}: handle {j} is no window caption"), hk == HitKind::Client, &format!("{hk:?}"));
            }
            // B with the frame as dragged (Reset and Save shown), once per size and start
            if k.grip == 0 && k.dir == 0 && !k.far {
                bar_check(v, c);
            }
            // V: on every fourth drag (each handle and size gets some), every far one, and the user's own (the
            // bottom-right corner a little toward the top left)
            if k.dir % 4 == 0 || k.far || (k.grip == 2 && k.dir == 5) {
                visible(v, c, &what, f, p, &g);
            }
            S.with(|s| {
                let mut s = s.borrow_mut();
                s.i += 1;
                s.sub = 0;
            });
            Some(0.01)
        }
    }
}
