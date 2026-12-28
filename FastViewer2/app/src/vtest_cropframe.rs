// `--test cropframe` (round 6, 6 Dec 2026), hidden. Report: the crop frame was awkward to use: the white lines
// being dragged didn't stay on the picture's edges. They must sit exactly on the picture, stay there when the window
// is resized or moved, and be easy to grab, like 1.32.1. Run on a video (tests\cropcase\show.mp4: a picture with dark
// bands at its top and bottom) with `--save-to <dir>`.
//   A  the frame lies exactly on the video as drawn (the video's own pixel place), and after every resize too: at
//      once (the next frame) and once the picture settled; the picture stays above the crop bar
//   B  the handles: (round 7) white brackets in the corners and bars on the sides' middles, inside the frame; round 6
//      (`--crop-r6`): 1.32.1's 12 DIP squares centred on the corners and the middles of the sides
//   C  the top line and its corners are grabbed, not the window (the drag strip at the top moved the window)
//   D  every side and corner is taken from either side of its line (the nearest wins) and shows its cursor
//   E  a drag of the top line moves it with the pointer, 1:1
//   F  the frame drawn on the dark bands' inner edges and saved: the copy (`edges` checks it frame by frame in the
//      .ps1) has none of the bands
use crate::ui::HitKind;
use crate::util::{self, Rect};
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::cell::RefCell;

#[derive(Default)]
struct St {
    ph: u32,
    bad: u32,
    sizes: usize,
}
thread_local! {
    static S: RefCell<St> = RefCell::new(St::default());
}
fn log(s: &str) {
    util::log(&format!("test cropframe: {s}"));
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
fn set_size(c: &mut Ctx, w: i32, h: i32) {
    c.acts.push(Act::Call(Box::new(move |hw| unsafe {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let _ = SetWindowPos(hw, None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    })));
}

/// The video's place on screen in DIPs, as the player draws it this frame (its own pixel rounding).
fn video_rect(c: &Ctx) -> Option<Rect> {
    let (dst, ang, target, stage) = c.ui.image_place?;
    let win = Rect::new(0.0, 0.0, c.ui.w, c.ui.h);
    let p = crate::player::place_for(dst, ang, target, stage.intersect(&win), c.ui.scale)?;
    let s = c.ui.scale;
    Some(Rect::new(p.x / s, p.y / s, p.w as f32 / s, p.h as f32 / s))
}

/// A: the frame (the whole picture while nothing is cropped) on the video, each edge within one screen pixel.
fn frame_on_video(v: &Viewer, c: &mut Ctx, when: &str) {
    let Some((f, _)) = v.t_crop_parts(&mut *c.ui) else { return chk(when, false, "no crop") };
    let Some(vr) = video_rect(c) else { return chk(when, false, "no video place") };
    let px = 1.0 / c.ui.scale + 0.01;
    let d = [(f.x - vr.x).abs(), (f.y - vr.y).abs(), (f.r() - vr.r()).abs(), (f.b() - vr.b()).abs()];
    chk(&format!("A frame on the video {when}"), d.iter().all(|&e| e <= px), &format!("frame {:.1},{:.1} {:.1}x{:.1} video {:.1},{:.1} {:.1}x{:.1} (window {}x{})", f.x, f.y, f.w, f.h, vr.x, vr.y, vr.w, vr.h, c.ui.w, c.ui.h));
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    if step == 1 {
        log("start");
        return Some(1.0);
    }
    let ph = S.with(|s| s.borrow().ph);
    match ph {
        0 => {
            if v.t_video_ready().unwrap_or(0.0) <= 0.0 {
                return Some(0.2);
            }
            set_size(c, 1100, 700);
            v.t_crop_toggle(c);
            next();
            Some(1.0)
        }
        1 => {
            {
                let out = util::arg("--out").unwrap_or_else(|| ".".into());
                // (round 7: the window as the screen composes it, video included: round 6's frame was under the video)
                let ok = util::grab_window(windows::Win32::Foundation::HWND(v.t_hwnd() as _), &format!("{out}/cf_composed_open.png"));
                log(&format!("grab composed {ok}"));
            }
            frame_on_video(v, c, "after the glide in");
            // the picture above the crop bar
            let (f, g) = v.t_crop_parts(&mut *c.ui).unwrap();
            let bar_top = c.ui.h - 16.0 - 52.0;
            chk("A the picture above the crop bar", f.b() <= bar_top + 0.5, &format!("bottom {:.1}, bar at {bar_top:.1}", f.b()));
            // B
            // (round 7: brackets 24 DIPs long in the corners and bars 32 long on the sides' middles, inside the frame;
            // `--crop-r6`: round 6's 12 DIP squares centred on the lines)
            let ok = if util::flag("--crop-r6") {
                let spots = [(f.x, f.y), (f.r(), f.y), (f.r(), f.b()), (f.x, f.b()), (f.cx(), f.y), (f.r(), f.cy()), (f.cx(), f.b()), (f.x, f.cy())];
                g.iter().zip(spots).all(|(r, (x, y))| (r.w - 12.0).abs() < 0.6 && (r.h - 12.0).abs() < 0.6 && (r.cx() - x).abs() <= 0.6 && (r.cy() - y).abs() <= 0.6)
            } else {
                let corners = [(f.x, f.y), (f.r() - 24.0, f.y), (f.r() - 24.0, f.b() - 24.0), (f.x, f.b() - 24.0)];
                let c_ok = g[..4].iter().zip(corners).all(|(r, (x, y))| (r.w - 24.0).abs() < 0.6 && (r.h - 24.0).abs() < 0.6 && (r.x - x).abs() <= 0.6 && (r.y - y).abs() <= 0.6);
                let sides = [(f.cx(), f.y + 2.0, 32.0, 4.0), (f.r() - 2.0, f.cy(), 4.0, 32.0), (f.cx(), f.b() - 2.0, 32.0, 4.0), (f.x + 2.0, f.cy(), 4.0, 32.0)];
                let s_ok = g[4..].iter().zip(sides).all(|(r, (x, y, w, h))| (r.w - w).abs() < 0.6 && (r.h - h).abs() < 0.6 && (r.cx() - x).abs() <= 0.6 && (r.cy() - y).abs() <= 0.6);
                c_ok && s_ok
            };
            chk("B 8 handles: brackets in the corners and bars on the sides, inside the frame", ok, &format!("{:?}", g.iter().map(|r| format!("{:.1},{:.1} {:.1}x{:.1}", r.x, r.y, r.w, r.h)).collect::<Vec<_>>()));
            // C
            let top = c.ui.hit_kind(f.cx(), f.y);
            let corner = c.ui.hit_kind(f.x + 1.0, f.y + 1.0);
            chk("C the top line is no window caption", top == HitKind::Client && corner == HitKind::Client, &format!("top line at y {:.1}: {top:?}, corner {corner:?}", f.y));
            let away = c.ui.hit_kind(3.0, 30.0);
            chk("C the strip left of the picture still moves the window", away == HitKind::Caption, &format!("{away:?}"));
            // D: (point, part, cursor)
            let cases = [
                ("top, on the line", f.cx(), f.y, "grip4", 6),
                ("top, 10 inside", f.cx(), f.y + 10.0, "grip4", 6),
                ("top, 10 outside", f.cx(), f.y - 10.0, "grip4", 6),
                ("right, 8 inside", f.r() - 8.0, f.cy(), "grip5", 5),
                ("bottom, 12 outside", f.cx(), f.b() + 12.0, "grip6", 6),
                ("left, on the line", f.x, f.cy(), "grip7", 5),
                ("top-left corner", f.x + 4.0, f.y + 4.0, "grip0", 3),
                ("top-right corner", f.r() - 4.0, f.y + 4.0, "grip1", 4),
                ("bottom-right corner", f.r() + 5.0, f.b() + 5.0, "grip2", 3),
                ("bottom-left corner", f.x - 5.0, f.b() - 5.0, "grip3", 4),
                // (round 7: anywhere on a corner's bracket)
                ("top-left bracket's far end", f.x + 22.0, f.y + 2.0, "grip0", 3),
                ("bottom-right bracket's upper end", f.r() - 2.0, f.b() - 22.0, "grip2", 3),
                ("the middle", f.cx(), f.cy(), "move", 2),
            ];
            for (n, x, y, want, cur) in cases {
                let (z, k) = v.t_crop_zone(c.ui, x, y);
                let under = c.ui.hit(x, y).map(|h| format!("{} ({:.0},{:.0} {:.0}x{:.0})", c.ui.n(h).name, c.ui.n(h).rect.x, c.ui.n(h).rect.y, c.ui.n(h).rect.w, c.ui.n(h).rect.h)).unwrap_or_default();
                chk(&format!("D {n}"), z == want && k == cur, &format!("{z} cursor {k} at {x:.0},{y:.0} {under}"));
            }
            // E: the top line down by 40 DIPs with the pointer
            let (r0, _, place) = v.t_crop().unwrap();
            v.t_crop_press(c, f.cx(), f.y + 3.0);
            for i in 1..=8 {
                v.t_crop_drag(c, f.cx(), f.y + 3.0 + 5.0 * i as f32);
            }
            v.t_crop_release(c);
            let (r1, ..) = v.t_crop().unwrap();
            let moved = (r1[1] - r0[1]) * place.h as f64;
            chk("E the top line follows the pointer 1:1", (moved - 40.0).abs() < 0.5 && (r1[1] + r1[3] - 1.0).abs() < 1e-6, &format!("moved {moved:.2} DIPs"));
            let (f2, _) = v.t_crop_parts(&mut *c.ui).unwrap();
            chk("E the drawn line is where the pointer left it", (f2.y - (f.y + 40.0)).abs() <= 1.0, &format!("line at {:.1}, pointer at {:.1}", f2.y, f.y + 40.0));
            v.t_crop_set(c, [0.0, 0.0, 1.0, 1.0], 0);
            set_size(c, 820, 560);
            next();
            Some(0.02)
        }
        2 | 4 | 6 => {
            // the frame the very next frame after a resize: on the picture as drawn now (its glide included)
            frame_on_video(v, c, &format!("right after resize {}", ph / 2));
            next();
            Some(0.8)
        }
        3 | 5 | 7 => {
            frame_on_video(v, c, &format!("after resize {} settled", (ph - 1) / 2));
            let (f, _) = v.t_crop_parts(&mut *c.ui).unwrap();
            let bar_top = c.ui.h - 16.0 - 52.0;
            chk(&format!("A the picture above the crop bar after resize {}", (ph - 1) / 2), f.b() <= bar_top + 0.5, &format!("bottom {:.1}, bar at {bar_top:.1}", f.b()));
            let n = S.with(|s| {
                let mut s = s.borrow_mut();
                s.sizes += 1;
                s.sizes
            });
            match n {
                1 => set_size(c, 1400, 860),
                2 => set_size(c, 1000, 900),
                _ => set_size(c, 1100, 700),
            }
            next();
            Some(if n >= 3 { 1.0 } else { 0.02 })
        }
        8 => {
            // F: the frame on the dark bands' inner edges, as the user drew it (rows 21 and 1058 of 1080 are the first
            // and last of the picture in tests\cropcase\show.mp4; 1.32.1 the same), from screen points
            let (_, px, place) = v.t_crop().unwrap();
            let (f, _) = v.t_crop_parts(&mut *c.ui).unwrap();
            let y_top = place.y + (21.0 / px.1) as f32 * place.h;
            let y_bot = place.y + (1058.0 / px.1) as f32 * place.h;
            v.t_crop_press(c, f.cx(), f.y);
            v.t_crop_drag(c, f.cx(), y_top);
            v.t_crop_release(c);
            v.t_crop_press(c, f.cx(), f.b());
            v.t_crop_drag(c, f.cx(), y_bot);
            v.t_crop_release(c);
            let (r, ..) = v.t_crop().unwrap();
            log(&format!("F frame {:.4},{:.4},{:.4},{:.4} = rows {:.1} to {:.1}", r[0], r[1], r[2], r[3], r[1] * px.1, (r[1] + r[3]) * px.1));
            v.t_crop_save(c, false);
            next();
            Some(1.0)
        }
        9 => {
            if v.t_job().0 {
                return Some(0.3);
            }
            let bad = S.with(|s| s.borrow().bad);
            log(&format!("end: {bad} FAILED"));
            util::log("test cropframe end");
            c.acts.push(Act::Close);
            Some(30.0)
        }
        _ => Some(1.0),
    }
}
