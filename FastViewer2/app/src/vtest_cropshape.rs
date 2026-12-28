// `--test cropshape` (round 8, 7 Dec 2026). Report (check of build 21:42, on a real screen): the
// crop Shape menu did nothing: picking Square, 16:9, 9:16, 4:3, 3:4 or Original didn't change the frame. Picking
// a shape must set the frame to that shape right away (as large as fits, centred), and dragging a handle must then keep
// that shape, like 1.32.1. Every shape is tested with real clicks.
// Why: ui.rs close_menu sends MenuClosed BEFORE the pick (Ev::Menu); crop_event cleared its `menu` flag on MenuClosed
// and took a pick only while it was set: every pick was dropped. Round 5-7's tests set the shape directly
// (t_crop_set), never through the menu.
// For every shape, from the whole picture and from a frame inside it: the Shape button and the shape's row clicked
// with the window's own mouse (posted WM_LBUTTONDOWN / UP; `--real-mouse --show`: the real pointer, VISIBLE, ask
// first), then:
//   S  the button shows the shape; the frame has that shape in the picture's own pixels (Original: the picture's),
//      fits in the frame it came from, as big as fits (as wide or as high), around the same middle
//   K  each handle (8) dragged out and in (40 DIPs) and each corner far out (3000): the frame keeps the shape, stays on
//      the picture; moving the frame and drawing a new one keep it too
//   A  "Any shape" picked again: the frame stays as it is, and a side then moves on its own
use crate::util::{self, Rect};
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::cell::RefCell;

const SHAPES: [(&str, f64); 7] = [("Original", -1.0), ("Square", 1.0), ("16:9", 16.0 / 9.0), ("9:16", 9.0 / 16.0), ("4:3", 4.0 / 3.0), ("3:4", 3.0 / 4.0), ("Any shape", 0.0)];
const STARTS: [[f64; 4]; 2] = [[0.0, 0.0, 1.0, 1.0], [0.1, 0.2, 0.5, 0.55]];
const DIRS: [(f32, f32); 4] = [(1.0, 1.0), (-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0)];

#[derive(Default)]
struct St {
    started: bool,
    /// (start, shape)
    i: usize,
    sub: u32,
    /// the drags after a pick: index into the drag list
    d: usize,
    bad: u32,
    checks: u32,
    shaped: [f64; 4],
    press: (f32, f32),
    to: (f32, f32),
}
thread_local! {
    static S: RefCell<St> = RefCell::new(St::default());
}
fn log(s: &str) {
    util::log(&format!("test cropshape: {s}"));
}
fn chk(what: &str, ok: bool, d: &str) {
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.checks += 1;
        if !ok {
            s.bad += 1;
        }
    });
    if !ok {
        log(&format!("{what}: FAILED {d}"));
    }
}
fn real() -> bool {
    util::flag("--real-mouse")
}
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
        "hover" => (WM_MOUSEMOVE, 0),
        _ => (WM_LBUTTONUP, 0),
    };
    unsafe {
        let _ = PostMessageW(Some(hwnd), msg, WPARAM(wp), lp);
    }
}
fn click(v: &Viewer, c: &Ctx, x: f32, y: f32) {
    mouse(v, c, "hover", x, y);
    mouse(v, c, "down", x, y);
    mouse(v, c, "up", x, y);
}

/// The frame's width / height in the picture's own pixels.
fn aspect(r: [f64; 4], px: (f64, f64)) -> f64 {
    (r[2] * px.0) / (r[3] * px.1).max(1e-9)
}
fn want_ratio(shape: f64, px: (f64, f64)) -> f64 {
    if shape < 0.0 { px.0 / px.1 } else { shape }
}

/// The drags after a pick: (what, handle 0-7 or 8 = move or 9 = a new frame, dx, dy).
fn drags() -> Vec<(String, usize, f32, f32)> {
    let mut v = Vec::new();
    for g in 0..8 {
        // (the real mouse: two directions a handle, no far drags, the whole picture only: about 1.5 minutes)
        for &(dx, dy) in DIRS.iter().take(if real() { 2 } else { 4 }) {
            v.push((format!("handle {g} by {:+.0},{:+.0}", dx * 40.0, dy * 40.0), g, dx * 40.0, dy * 40.0));
        }
    }
    for g in 0..if real() { 0 } else { 4 } {
        let (dx, dy) = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)][g];
        v.push((format!("corner {g} far out"), g, dx * 3000.0, dy * 3000.0));
    }
    v.push(("the frame moved".into(), 8, 30.0, 20.0));
    v.push(("a new frame drawn".into(), 9, 120.0, 50.0));
    v
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    if step == 1 {
        log(&format!("start ({})", if real() { "the real mouse" } else { "window messages" }));
        return Some(1.0);
    }
    if !S.with(|s| s.borrow().started) {
        if v.t_player().map(|p| p.playing()).unwrap_or(false) {
            v.t_toggle_play(c);
            return Some(0.5);
        }
        if v.t_crop().is_none() {
            v.t_crop_toggle(c);
            return Some(1.0);
        }
        S.with(|s| s.borrow_mut().started = true);
    }
    let (i, sub) = S.with(|s| (s.borrow().i, s.borrow().sub));
    let n = if real() { 1 } else { STARTS.len() } * SHAPES.len();
    if i >= n {
        let (bad, checks) = S.with(|s| (s.borrow().bad, s.borrow().checks));
        log(&format!("end: {checks} checks, {bad} FAILED"));
        util::log("test cropshape end");
        c.acts.push(Act::Close);
        return Some(30.0);
    }
    let (start, (name, ratio)) = (STARTS[i / SHAPES.len()], SHAPES[i % SHAPES.len()]);
    let set_sub = |n: u32| S.with(|s| s.borrow_mut().sub = n);
    let pause = if real() { 0.06 } else { 0.03 };
    match sub {
        0 => {
            // the start frame, any shape (Any shape itself is picked from a 16:9 frame: it must stay)
            if ratio == 0.0 {
                v.t_crop_set(c, start, 3);
            } else {
                v.t_crop_set(c, start, 0);
            }
            set_sub(1);
            Some(0.2)
        }
        1 => {
            // the Shape button, clicked
            let Some((b, _)) = v.t_crop_shape() else { return Some(0.2) };
            if c.ui.layout_dirty {
                c.ui.layout();
            }
            let r = c.ui.n(b).rect;
            click(v, c, r.cx(), r.cy());
            set_sub(2);
            Some(0.5)
        }
        2 => {
            // its row in the menu, clicked
            let Some((x, y)) = c.ui.t_menu_row(name) else {
                chk(&format!("S {name}: the menu opened with its row"), false, "no menu / no row");
                set_sub(5);
                return Some(0.1);
            };
            let before = S.with(|s| s.borrow().shaped);
            let _ = before;
            let (r0, ..) = v.t_crop().unwrap();
            S.with(|s| s.borrow_mut().shaped = r0);
            click(v, c, x, y);
            set_sub(3);
            Some(0.5)
        }
        3 => {
            // S
            let (r, px, _) = v.t_crop().unwrap();
            let r0 = S.with(|s| s.borrow().shaped);
            let (_, shape_now) = v.t_crop_shape().unwrap();
            let label = v.t_crop_row(c.ui);
            // (the app's own order of its shapes)
            let app = ["Any shape", "Original", "Square", "16:9", "9:16", "4:3", "3:4"];
            let shape_name_ok = app.get(shape_now) == Some(&name);
            let what = format!("{name} from {}", if start[2] >= 1.0 { "the whole picture" } else { "a frame inside" });
            chk(&format!("S {what}: the shape is set"), shape_name_ok && label.contains(&format!("[{name}]")), &format!("shape {shape_now}, bar {label}"));
            if ratio == 0.0 {
                chk(&format!("S {what}: the frame stays as it was"), (0..4).all(|j| (r[j] - r0[j]).abs() < 1e-6), &format!("{r:?} was {r0:?}"));
            } else {
                let want = want_ratio(ratio, px);
                let a = aspect(r, px);
                chk(&format!("S {what}: the frame has the shape"), (a / want - 1.0).abs() < 0.004, &format!("{a:.4} want {want:.4} ({:.1} x {:.1} px)", r[2] * px.0, r[3] * px.1));
                let inside = r[0] >= r0[0] - 1e-6 && r[1] >= r0[1] - 1e-6 && r[0] + r[2] <= r0[0] + r0[2] + 1e-6 && r[1] + r[3] <= r0[1] + r0[3] + 1e-6;
                let full = (r[2] - r0[2]).abs() * px.0 < 1.0 || (r[3] - r0[3]).abs() * px.1 < 1.0;
                let mid = ((r[0] + r[2] / 2.0) - (r0[0] + r0[2] / 2.0)).abs() * px.0 < 1.0 && ((r[1] + r[3] / 2.0) - (r0[1] + r0[3] / 2.0)).abs() * px.1 < 1.0;
                chk(&format!("S {what}: as big as fits in the frame, around its middle"), inside && full && mid, &format!("{r:?} from {r0:?}"));
            }
            // a picture of the frame right after the pick (the window as the screen composes it)
            {
                let out = util::arg("--out").unwrap_or_else(|| ".".into());
                let _ = util::grab_window(windows::Win32::Foundation::HWND(v.t_hwnd() as _), &format!("{out}/cs_{i:02}_{}.png", name.replace(':', "x").replace(' ', "_")));
            }
            S.with(|s| {
                let mut s = s.borrow_mut();
                s.shaped = r;
                s.d = 0;
            });
            set_sub(10);
            Some(0.1)
        }
        10 => {
            // K: the next drag from the shaped frame
            let d = S.with(|s| s.borrow().d);
            let list = drags();
            if d >= list.len() {
                set_sub(5);
                return Some(0.01);
            }
            let shaped = S.with(|s| s.borrow().shaped);
            let (_, shape_now) = v.t_crop_shape().unwrap();
            v.t_crop_set(c, shaped, shape_now);
            set_sub(11);
            Some(0.05)
        }
        11 => {
            let d = S.with(|s| s.borrow().d);
            let (_, g, dx, dy) = drags()[d].clone();
            let Some((f, grips)) = v.t_crop_parts(&mut *c.ui) else { return Some(0.1) };
            let (x, y) = match g {
                0..=7 => {
                    let r = grips[g];
                    if r.w < 1.0 {
                        S.with(|s| s.borrow_mut().d += 1);
                        set_sub(10);
                        return Some(0.01);
                    }
                    match g {
                        0 | 1 => (r.cx(), r.y + 2.0),
                        2 | 3 => (r.cx(), r.b() - 2.0),
                        _ => (r.cx(), r.cy()),
                    }
                }
                8 => (f.cx(), f.cy()),
                _ => {
                    // outside the frame, on the picture (a new frame)
                    let (_, _, p) = v.t_crop().unwrap();
                    (p.x + 4.0, p.y + 4.0)
                }
            };
            S.with(|s| {
                let mut s = s.borrow_mut();
                s.press = (x, y);
                s.to = (x + dx, y + dy);
            });
            mouse(v, c, "hover", x, y);
            mouse(v, c, "down", x, y);
            set_sub(12);
            Some(pause)
        }
        12..=17 => {
            let ((x0, y0), (x1, y1)) = S.with(|s| (s.borrow().press, s.borrow().to));
            let t = (sub - 11) as f32 / 6.0;
            mouse(v, c, "move", x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
            set_sub(sub + 1);
            Some(pause)
        }
        18 => {
            let (x1, y1) = S.with(|s| s.borrow().to);
            mouse(v, c, "up", x1, y1);
            set_sub(19);
            Some(pause * 2.0)
        }
        19 => {
            let d = S.with(|s| s.borrow().d);
            let (what, g, ..) = drags()[d].clone();
            let (r, px, _) = v.t_crop().unwrap();
            let shaped = S.with(|s| s.borrow().shaped);
            let tag = format!("{name} from {}, {what}", if start[2] >= 1.0 { "the whole picture" } else { "a frame inside" });
            let on = r[0] >= -1e-6 && r[1] >= -1e-6 && r[0] + r[2] <= 1.0 + 1e-6 && r[1] + r[3] <= 1.0 + 1e-6;
            chk(&format!("K {tag}: on the picture"), on, &format!("{r:?}"));
            if ratio != 0.0 {
                let want = want_ratio(ratio, px);
                let a = aspect(r, px);
                chk(&format!("K {tag}: keeps the shape"), (a / want - 1.0).abs() < 0.006, &format!("{a:.4} want {want:.4} ({:.1} x {:.1} px)", r[2] * px.0, r[3] * px.1));
                // (a drag into the frame always changes it: the drag was taken)
                let (_, _, dx, dy) = drags()[d].clone();
                let inward = match g {
                    0 => dx > 0.0 && dy > 0.0,
                    1 => dx < 0.0 && dy > 0.0,
                    2 => dx < 0.0 && dy < 0.0,
                    3 => dx > 0.0 && dy < 0.0,
                    4 => dy > 0.0,
                    5 => dx < 0.0,
                    6 => dy < 0.0,
                    7 => dx > 0.0,
                    _ => false,
                };
                if inward {
                    let moved = (0..4).any(|j| (r[j] - shaped[j]).abs() > 1e-4);
                    chk(&format!("K {tag}: the drag into the frame changed it"), moved, &format!("{r:?}"));
                }
            } else if g == 5 && drags()[d].2 < 0.0 {
                // A: Any shape: the right side alone moves
                let same_h = (r[3] - shaped[3]).abs() < 1e-6 && (r[1] - shaped[1]).abs() < 1e-6;
                chk(&format!("A {tag}: a side moves on its own"), same_h && (r[2] - shaped[2]).abs() > 1e-3, &format!("{r:?} from {shaped:?}"));
            }
            S.with(|s| s.borrow_mut().d += 1);
            set_sub(10);
            Some(0.01)
        }
        _ => {
            // the next shape (or start)
            S.with(|s| {
                let mut s = s.borrow_mut();
                s.i += 1;
                s.sub = 0;
            });
            Some(0.05)
        }
    }
}

#[allow(dead_code)]
fn _r(_: Rect) {}
