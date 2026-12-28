// `--test trimkeys` (phase 4b chat 3, 6 Dec 2026): a real-screen check of build 10:02 found:
//   Space while trimming opened the "..." menu (the one the trim bar was opened from), even though that menu isn't
//    visible in trim mode;  /  with loop on while trimming, it looped the whole video instead of the selected
//    part.
// Keys and clicks go through the WINDOW as messages (posted to it: its message loop translates them and window.rs
// decides who gets each one, the UI's focused control or the viewer), the way a keyboard's and a mouse's do; with
// `--show --real-keys` keys are real input (SendInput) instead. The loop is the player's own: its position is read
// 20 times a second while it plays.
// In the order they run (ORDER):
//   0-1. the trim bar opened FROM a "..." menu (a click on the button; End, Up to "Trim", Enter)
//   6-8. Repeat turned on with the R key, a selection 2..4 s, playing started by a click on the video
//        (mouse.click=play): the position stays in 2..4 s and wraps around
//   9-10. R off and on again while it plays: still only the selection
//   2-4. Space, Space: play / pause, no menu (the "..." button that opened the trim bar still has the focus)
//   5.   22 x Tab (the keyboard focus walks every button, the trim bar's too) + Space: only play / pause each time,
//        nothing of the button (Replace original, Save clip, Cancel...); then Esc
//   11-12. Esc ended trimming: Repeat loops the whole video again
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, App, Ctx};
use std::cell::RefCell;

#[derive(Default)]
struct St {
    ph: u32,
    t0: f64,
    bad: u32,
    step: u32,
    k: usize,
    round: u32,
    before: bool,
    r0: bool,
    lo: f64,
    hi: f64,
    last: f64,
    wraps: u32,
    samples: u32,
}

thread_local! {
    static S: RefCell<St> = RefCell::new(St::default());
}

fn log(s: &str) {
    util::log(&format!("test trimkeys: {s}"));
}
fn chk(what: &str, ok: bool, d: &str) {
    if !ok {
        S.with(|s| s.borrow_mut().bad += 1);
    }
    log(&format!("{what}: {} {d}", if ok { "ok" } else { "FAILED" }));
}
/// The phases in the order they run: the loop first, right after the trim bar opened from the menu (the user's way:
/// nothing had played the selection yet, Space opened the menu), then Space and Tab, then Esc.
const ORDER: [u32; 13] = [0, 1, 6, 7, 8, 9, 10, 2, 3, 4, 5, 11, 12];
fn ph() -> u32 {
    S.with(|s| ORDER.get(s.borrow().ph as usize).copied().unwrap_or(99))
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

fn hwnd(v: &Viewer) -> windows::Win32::Foundation::HWND {
    windows::Win32::Foundation::HWND(v.t_hwnd() as _)
}
fn post(v: &Viewer, msg: u32, wp: usize, lp: isize) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(hwnd(v)), msg, WPARAM(wp), LPARAM(lp));
    }
}
/// A key pressed and let go: through the window's message loop (or real input with --show --real-keys).
fn key(v: &Viewer, vk: u16) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
    if util::flag("--show") && util::flag("--real-keys") {
        let ki = |up: bool| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, time: 0, dwExtraInfo: 0 } } };
        unsafe {
            SendInput(&[ki(false), ki(true)], std::mem::size_of::<INPUT>() as i32);
        }
        return;
    }
    let scan = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_VSC) } as isize;
    // (marked as a test's key: a hidden window drops every other key message, so it never takes the user's typing)
    let mark = (crate::window::TEST_KEY as isize) << 25;
    post(v, WM_KEYDOWN, vk as usize, 1 | scan << 16 | mark);
    post(v, WM_KEYUP, vk as usize, 1 | scan << 16 | mark | 0xC000_0000u32 as isize);
}
/// A click (DIPs in the window): through the window's message loop.
fn click(v: &Viewer, c: &Ctx, x: f32, y: f32) {
    use windows::Win32::UI::WindowsAndMessaging::*;
    let (px, py) = (((x * c.ui.scale).round() as i32 + c.ui.origin_px.0), ((y * c.ui.scale).round() as i32 + c.ui.origin_px.1));
    let lp = ((py as u32 & 0xffff) << 16 | (px as u32 & 0xffff)) as isize;
    post(v, WM_MOUSEMOVE, 0, lp);
    post(v, WM_LBUTTONDOWN, 1, lp);
    post(v, WM_LBUTTONUP, 0, lp);
}

fn playing(v: &Viewer) -> bool {
    v.t_player().map(|p| p.playing()).unwrap_or(false)
}
fn pos(v: &Viewer) -> f64 {
    v.t_player().map(|p| p.position()).unwrap_or(-1.0)
}
fn busy(v: &Viewer) -> bool {
    v.t_job().0
}
/// The loop's samples start now.
fn sample_start(v: &Viewer) {
    let p = pos(v);
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.lo = p;
        s.hi = p;
        s.last = p;
        s.wraps = 0;
        s.samples = 0;
    });
}
fn sample(v: &Viewer) {
    let p = pos(v);
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.lo = s.lo.min(p);
        s.hi = s.hi.max(p);
        if p < s.last - 0.5 {
            s.wraps += 1;
        }
        s.last = p;
        s.samples += 1;
    });
}
fn samples() -> (f64, f64, u32, u32) {
    S.with(|s| {
        let s = s.borrow();
        (s.lo, s.hi, s.wraps, s.samples)
    })
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    if step == 1 {
        S.with(|s| s.borrow_mut().t0 = crate::anim::now());
        log("start");
        return Some(1.0);
    }
    let st = S.with(|s| {
        let mut s = s.borrow_mut();
        s.step += 1;
        s.step
    });
    match ph() {
        // 0-1. the trim bar from a "..." menu
        0 => {
            if v.t_video_ready().is_none() {
                return if since() > 15.0 { end(c, "the video never got ready") } else { Some(0.2) };
            }
            if let Some(p) = v.t_player() {
                p.set_playing(false);
            }
            let b = v.t_more_buttons(c.ui);
            log(&format!("\"...\" buttons: {:?}", b.iter().map(|x| x.0.clone()).collect::<Vec<_>>()));
            let Some((n, r)) = b.first().cloned() else { return end(c, "no \"...\" button shown") };
            log(&format!("a click on {n}"));
            click(v, c, r.cx(), r.y + r.h / 2.0);
            next();
            Some(0.6)
        }
        1 => {
            let rows = v.t_open_menu_rows(c.ui);
            if let Some(i) = rows.iter().position(|r| r == "Trim") {
                // with keys (the menu is taller than the window: "Trim" may be scrolled out of sight): End, then Up
                // to it, Enter
                log(&format!("\"Trim\" is row {} of {}: End, {} x Up, Enter", i + 1, rows.len(), rows.len() - 1 - i));
                key(v, VK_END.0);
                for _ in i + 1..rows.len() {
                    key(v, VK_UP.0);
                }
                key(v, VK_RETURN.0);
                next();
                return Some(1.0);
            }
            // not in this one: closed first (a click while a menu is open only closes it), then the next "..." button
            if c.ui.open_menu.is_some() {
                key(v, VK_ESCAPE.0);
                return if st > 10 { end(c, "a \"...\" menu stays open") } else { Some(0.5) };
            }
            let k = S.with(|s| {
                let mut s = s.borrow_mut();
                s.k += 1;
                s.k
            });
            let b = v.t_more_buttons(c.ui);
            if k >= b.len() {
                return end(c, "no \"Trim\" in a \"...\" menu");
            }
            log(&format!("no Trim there; a click on {}", b[k].0));
            let r = b[k].1;
            click(v, c, r.cx(), r.y + r.h / 2.0);
            Some(0.6)
        }
        // 2-4. Space twice
        2 => {
            chk("the trim bar opened from the \"...\" menu", v.t_trim().is_some(), &format!("(menu open {}, rows {:?}, hot {:?})", c.ui.open_menu.is_some(), v.t_open_menu_rows(c.ui), c.ui.hot));
            let f = c.ui.focus;
            log(&format!("keyboard focus: {:?} (hidden {})", f, f.map(|f| !c.ui.shown_all(f)).unwrap_or(false)));
            key(v, VK_SPACE.0);
            next();
            Some(0.7)
        }
        3 => {
            chk("Space while trimming: no menu opens", c.ui.open_menu.is_none(), "");
            chk("Space while trimming: it plays", playing(v) && v.t_trim().is_some(), &format!("(playing {}, trimming {})", playing(v), v.t_trim().is_some()));
            key(v, VK_SPACE.0);
            next();
            Some(0.6)
        }
        4 => {
            chk("Space again: paused, no menu", !playing(v) && c.ui.open_menu.is_none(), &format!("(playing {})", playing(v)));
            next();
            Some(0.1)
        }
        // 5. Tab + Space, 10 rounds
        5 => {
            let round = S.with(|s| s.borrow().round);
            if st % 2 == 1 {
                if round >= 22 {
                    if playing(v) {
                        key(v, VK_SPACE.0);
                    }
                    key(v, VK_ESCAPE.0);
                    next();
                    return Some(0.8);
                }
                S.with(|s| s.borrow_mut().before = playing(v));
                key(v, VK_TAB.0);
                key(v, VK_SPACE.0);
                return Some(0.5);
            }
            let before = S.with(|s| s.borrow().before);
            let f = c.ui.focus.map(|f| c.ui.n(f).name.clone()).unwrap_or_default();
            let ok = playing(v) != before && c.ui.open_menu.is_none() && c.ui.modal.is_none() && v.t_trim().is_some() && !busy(v) && v.t_trim_sound_rows().is_none();
            chk(&format!("Tab {} + Space: only play / pause (focus on \"{f}\")", round + 1), ok, &format!("(playing {} -> {}, menu {}, dialog {}, trimming {}, job {}, sound panel {})", before, playing(v), c.ui.open_menu.is_some(), c.ui.modal.is_some(), v.t_trim().is_some(), busy(v), v.t_trim_sound_rows().is_some()));
            if c.ui.open_menu.is_some() || c.ui.modal.is_some() {
                key(v, VK_ESCAPE.0);
            }
            S.with(|s| s.borrow_mut().round += 1);
            Some(0.3)
        }
        // 6-8. Repeat on with R, a selection 2..4 s, a click on the video plays it
        6 => {
            if v.t_trim().is_none() {
                return end(c, "trimming ended");
            }
            let r0 = v.t_repeat_on();
            S.with(|s| s.borrow_mut().r0 = r0);
            key(v, 0x52); // R
            next();
            Some(0.5)
        }
        7 => {
            let r0 = S.with(|s| s.borrow().r0);
            chk("R while trimming switches Repeat", v.t_repeat_on() != r0, &format!("({} -> {})", r0, v.t_repeat_on()));
            if !v.t_repeat_on() {
                key(v, 0x52);
                return Some(0.5);
            }
            v.t_trim_set(c, 2.0, 4.0);
            if let Some(p) = v.t_player() {
                p.seek(2.5);
            }
            // a click on the video (mouse.click=play), the user's way
            let r = c.ui.image_place.map(|p| p.0).unwrap_or(crate::util::Rect::new(0.0, 0.0, c.ui.w, c.ui.h * 0.6));
            click(v, c, r.cx(), r.y + r.h * 0.4);
            next();
            Some(0.4)
        }
        8 => {
            if st == 1 {
                chk("a click on the video plays (trimming)", playing(v), "");
                sample_start(v);
            }
            if since() < 6.0 {
                sample(v);
                return Some(0.05);
            }
            let (lo, hi, w, n) = samples();
            chk("Repeat on, started by a click: only the selection 2.00..4.00 loops", lo >= 1.95 && hi <= 4.05 && w >= 2, &format!("(position {lo:.2}..{hi:.2}, {w} wraps, {n} reads)"));
            // 9. R off and on while it plays
            key(v, 0x52);
            next();
            Some(0.5)
        }
        9 => {
            key(v, 0x52);
            next();
            Some(0.3)
        }
        10 => {
            if st == 1 {
                chk("R off and on again: Repeat on, still playing", v.t_repeat_on() && playing(v), &format!("(repeat {}, playing {})", v.t_repeat_on(), playing(v)));
                sample_start(v);
            }
            if since() < 4.0 {
                sample(v);
                return Some(0.05);
            }
            let (lo, hi, w, n) = samples();
            chk("after R off / on: still only the selection loops", lo >= 1.95 && hi <= 4.05 && w >= 1, &format!("(position {lo:.2}..{hi:.2}, {w} wraps, {n} reads)"));
            if let Some(p) = v.t_player() {
                p.set_playing(false);
            }
            next();
            Some(0.5)
        }
        // 11-12. trimming ended: Repeat is the whole video again
        11 => {
            chk("Esc ends trimming", v.t_trim().is_none(), "");
            let d = v.t_video_ready().unwrap_or(0.0);
            if let Some(p) = v.t_player() {
                p.seek((d - 1.0).max(0.0));
                // (directly: the Tab rounds left the keyboard focus on a window button, where Space presses it)
                p.set_playing(true);
            }
            next();
            Some(0.3)
        }
        12 => {
            if st == 1 {
                sample_start(v);
            }
            if since() < 2.5 {
                sample(v);
                return Some(0.05);
            }
            let d = v.t_video_ready().unwrap_or(0.0);
            let (lo, hi, w, n) = samples();
            chk("after trimming, Repeat loops the whole video again", hi > d - 0.6 && lo < 1.5 && w >= 1 && playing(v), &format!("(position {lo:.2}..{hi:.2} of {d:.2}, {w} wraps, {n} reads, playing {})", playing(v)));
            end(c, "done")
        }
        _ => end(c, "done"),
    }
}

fn end(c: &mut Ctx, why: &str) -> Option<f64> {
    let bad = S.with(|s| s.borrow().bad);
    log(&format!("end ({why}): {}", if bad == 0 { "all ok".to_string() } else { format!("{bad} FAILED") }));
    util::log("test trimkeys end");
    c.acts.push(Act::Close);
    Some(30.0)
}
