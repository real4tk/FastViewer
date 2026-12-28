// `--test winedges` (round 8, 7 Dec 2026). Report (check of build 21:42): when resizing, the grab areas on the
// window's outer edges were off. The corner grab areas were not in the corners, so grabbing a corner didn't resize
// diagonally, probably since the invisible border was removed for the edge-strip fix. Every edge and all four corners
// must grab exactly where they look, with the right arrow cursor, in every look, at every window size, maximized and
// not. Tested with the real mouse at every corner and side.
// Why: window.rs WM_NCHITTEST tested the left / right sides before the top, so the top corners' pixels said "left" /
// "right" (sideways only), and the bottom corners reached only ~12 px along each side (window::edge_hit now).
//
// Hidden (every look, 3 window sizes): WM_NCHITTEST as Windows asks it (SendMessage, screen points) at every corner
// (the corner pixel, along both of its sides to the corner's reach), along every side (its middle, every depth of the
// band) and just inside the band; the cursor Windows then shows for it (WM_SETCURSOR, the cursor set); the window's
// visible edge is its real edge (no invisible border); maximized: no resize anywhere (window::edge_hit as the window
// asks it). `--edges-old`: round 7's zones (the control).
// `--real-mouse --show` (VISIBLE, after the user's yes): the real pointer on each corner and side at 2 sizes and
// maximized: the cursor shown (GetCursorInfo), then pressed and dragged 40 px out: the window's rect must grow on
// exactly that corner's / side's edges (maximized: the cursor only, no drag).
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::Duration;
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

const LOOKS: [&str; 8] = ["Halo", "Ink", "Glass", "Photos", "Clean", "Midnight", "Neutral", "Custom"];
const SIZES: [(i32, i32); 3] = [(1100, 700), (520, 400), (1700, 1000)];

static BAD: AtomicU32 = AtomicU32::new(0);
static CHECKS: AtomicU32 = AtomicU32::new(0);
static DONE: AtomicBool = AtomicBool::new(false);

#[derive(Default)]
struct St {
    look: usize,
    size: usize,
    sub: u32,
    started: bool,
}
thread_local! {
    static S: RefCell<St> = RefCell::new(St::default());
}
fn log(s: &str) {
    util::log(&format!("test winedges: {s}"));
}
fn chk(what: &str, ok: bool, d: &str) {
    CHECKS.fetch_add(1, Ordering::Relaxed);
    if !ok {
        let n = BAD.fetch_add(1, Ordering::Relaxed);
        if n < 300 {
            log(&format!("{what}: FAILED {d}"));
        }
    }
}
fn name(code: u32) -> &'static str {
    match code {
        HTLEFT => "left",
        HTRIGHT => "right",
        HTTOP => "top",
        HTBOTTOM => "bottom",
        HTTOPLEFT => "top-left",
        HTTOPRIGHT => "top-right",
        HTBOTTOMLEFT => "bottom-left",
        HTBOTTOMRIGHT => "bottom-right",
        HTCLIENT => "client",
        HTCAPTION => "caption",
        _ => "other",
    }
}
fn sizing(code: u32) -> bool {
    (HTLEFT..=HTBOTTOMRIGHT).contains(&code)
}
fn cursor_for(code: u32) -> windows::core::PCWSTR {
    match code {
        HTTOPLEFT | HTBOTTOMRIGHT => IDC_SIZENWSE,
        HTTOPRIGHT | HTBOTTOMLEFT => IDC_SIZENESW,
        HTLEFT | HTRIGHT => IDC_SIZEWE,
        HTTOP | HTBOTTOM => IDC_SIZENS,
        _ => IDC_ARROW,
    }
}

/// (what, x, y, the code wanted) for a client area w x h with the band e and the corners' reach c; None = no resize.
fn points(w: i32, h: i32, e: i32, c: i32) -> Vec<(String, i32, i32, Option<u32>)> {
    let mut v = Vec::new();
    // corners: (x from the left or right, y from the top or bottom)
    let corners = [("top-left", HTTOPLEFT, false, false), ("top-right", HTTOPRIGHT, true, false), ("bottom-right", HTBOTTOMRIGHT, true, true), ("bottom-left", HTBOTTOMLEFT, false, true)];
    for (n, code, rx, by) in corners {
        let at = |dx: i32, dy: i32| (if rx { w - 1 - dx } else { dx }, if by { h - 1 - dy } else { dy });
        for (k, (dx, dy)) in [(0, 0), (1, 1), (3, 3), (e - 1, e - 1), (c - 1, 0), (c - 1, e - 1), (0, c - 1), (e - 1, c - 1), (c / 2, 2), (2, c / 2)].into_iter().enumerate() {
            let (x, y) = at(dx, dy);
            v.push((format!("{n} corner, point {k} ({dx},{dy} in)"), x, y, Some(code)));
        }
    }
    // sides: the middle at every depth of the band, and just past the corners' reach
    let sides = [("top", HTTOP), ("right", HTRIGHT), ("bottom", HTBOTTOM), ("left", HTLEFT)];
    for (n, code) in sides {
        for d in [0, 1, e / 2, e - 1] {
            let (x, y) = match code {
                HTTOP => (w / 2, d),
                HTBOTTOM => (w / 2, h - 1 - d),
                HTLEFT => (d, h / 2),
                _ => (w - 1 - d, h / 2),
            };
            v.push((format!("{n} side, middle, {d} in"), x, y, Some(code)));
        }
        let (x, y) = match code {
            HTTOP => (c + 1, 1),
            HTBOTTOM => (w - 2 - c, h - 2),
            HTLEFT => (1, h - 2 - c),
            _ => (w - 2, c + 1),
        };
        v.push((format!("{n} side, just past the corner"), x, y, Some(code)));
        // just inside the band: no resize
        let (x, y) = match code {
            HTTOP => (w / 2, e + 1),
            HTBOTTOM => (w / 2, h - 2 - e),
            HTLEFT => (e + 1, h / 2),
            _ => (w - 2 - e, h / 2),
        };
        v.push((format!("{n} side, just inside the band"), x, y, None));
    }
    v
}

/// The zones near each corner, pixel by pixel (32 x 32), as Windows gets them: one log line a row, a letter a pixel
/// (tests\round8_pairs.py draws them).
fn zone_map(hwnd: HWND, tag: &str) {
    unsafe {
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let (w, h) = (rc.right, rc.bottom);
        for (n, ox, oy) in [("top-left", 0, 0), ("top-right", w - 32, 0), ("bottom-right", w - 32, h - 32), ("bottom-left", 0, h - 32)] {
            for y in 0..32 {
                let mut row = String::new();
                for x in 0..32 {
                    let mut p = POINT { x: ox + x, y: oy + y };
                    let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut p);
                    let lp = LPARAM((((p.y as i16 as u16 as isize) << 16) | (p.x as i16 as u16 as isize)) as isize);
                    let got = SendMessageW(hwnd, WM_NCHITTEST, Some(WPARAM(0)), Some(lp)).0 as u32;
                    row.push(match got {
                        HTLEFT => 'l',
                        HTRIGHT => 'r',
                        HTTOP => 't',
                        HTBOTTOM => 'b',
                        HTTOPLEFT => '1',
                        HTTOPRIGHT => '2',
                        HTBOTTOMRIGHT => '3',
                        HTBOTTOMLEFT => '4',
                        HTCAPTION => 'c',
                        _ => '.',
                    });
                }
                log(&format!("map {tag} {n} {y:02} {row}"));
            }
        }
    }
}

fn hidden_checks(hwnd: HWND, tag: &str) {
    if tag.starts_with("Custom 1100x700") {
        zone_map(hwnd, tag);
    }
    unsafe {
        let mut rc = RECT::default();
        let _ = GetClientRect(hwnd, &mut rc);
        let (w, h) = (rc.right, rc.bottom);
        let (e, c, all) = crate::window::edge_sizes(hwnd);
        // the visible edge is the real edge: the client area fills the window rect
        let mut wr = RECT::default();
        let _ = GetWindowRect(hwnd, &mut wr);
        let mut o = POINT::default();
        let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut o);
        chk(&format!("{tag}: no invisible border"), o.x == wr.left && o.y == wr.top && wr.right - wr.left == w && wr.bottom - wr.top == h, &format!("window {wr:?}, client at {},{} {w}x{h}", o.x, o.y));
        chk(&format!("{tag}: the window's own edges resize it"), all, "");
        for (what, x, y, want) in points(w, h, e, c) {
            let mut p = POINT { x, y };
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut p);
            let lp = LPARAM((((p.y as i16 as u16 as isize) << 16) | (p.x as i16 as u16 as isize)) as isize);
            let got = SendMessageW(hwnd, WM_NCHITTEST, Some(WPARAM(0)), Some(lp)).0 as u32;
            let ok = match want {
                Some(code) => got == code,
                None => !sizing(got),
            };
            chk(&format!("{tag}: {what}"), ok, &format!("at {x},{y} of {w}x{h}: {} (want {})", name(got), want.map(name).unwrap_or("no resize")));
            // the cursor Windows shows there
            if sizing(got) {
                let _ = SendMessageW(hwnd, WM_SETCURSOR, Some(WPARAM(hwnd.0 as usize)), Some(LPARAM(((WM_MOUSEMOVE as isize) << 16) | got as isize)));
                let cur = GetCursor();
                let wantc = LoadCursorW(None, cursor_for(got)).unwrap_or_default();
                chk(&format!("{tag}: {what}: its cursor"), cur == wantc, &format!("{} cursor {:?}", name(got), cur.0));
            }
            // maximized: the same point resizes nothing
            let zm = crate::window::edge_hit(x, y, w, h, e, c, all, true);
            chk(&format!("{tag} maximized: {what}"), zm.is_none(), &format!("{:?}", zm.map(name)));
        }
    }
}

// ------------------------------------------------------------------------------------------- the real mouse
fn front(h: HWND) {
    unsafe {
        use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
        let fg = GetForegroundWindow();
        let ft = GetWindowThreadProcessId(fg, None);
        let me = GetCurrentThreadId();
        if ft != me && ft != 0 {
            let _ = AttachThreadInput(me, ft, true);
        }
        let _ = BringWindowToTop(h);
        let _ = SetForegroundWindow(h);
        if ft != me && ft != 0 {
            let _ = AttachThreadInput(me, ft, false);
        }
    }
}
fn win_rect(h: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut r);
    }
    r
}
fn cursor_now() -> isize {
    unsafe {
        let mut ci = CURSORINFO { cbSize: std::mem::size_of::<CURSORINFO>() as u32, ..Default::default() };
        let _ = GetCursorInfo(&mut ci);
        ci.hCursor.0 as isize
    }
}

fn real_thread(hw: isize) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let hwnd = HWND(hw as _);
    let mouse = crate::vtest_behind::mouse;
    let sleep = |ms: u64| std::thread::sleep(Duration::from_millis(ms));
    let mut home = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut home);
    }
    for (state, size) in [("1100x700", Some((1100, 700))), ("560x420", Some((560, 420))), ("maximized", None)] {
        unsafe {
            match size {
                Some((w, h)) => {
                    let _ = ShowWindow(hwnd, SW_RESTORE);
                    sleep(400);
                    let _ = SetWindowPos(hwnd, None, 240, 140, w, h, SWP_NOZORDER);
                }
                None => {
                    let _ = ShowWindow(hwnd, SW_MAXIMIZE);
                }
            }
        }
        sleep(900);
        front(hwnd);
        let (_, c, _) = crate::window::edge_sizes(hwnd);
        let zoomed = size.is_none();
        let zones: [(&str, u32, f32, f32); 8] = [
            ("top-left", HTTOPLEFT, 0.0, 0.0),
            ("top", HTTOP, 0.5, 0.0),
            ("top-right", HTTOPRIGHT, 1.0, 0.0),
            ("right", HTRIGHT, 1.0, 0.5),
            ("bottom-right", HTBOTTOMRIGHT, 1.0, 1.0),
            ("bottom", HTBOTTOM, 0.5, 1.0),
            ("bottom-left", HTBOTTOMLEFT, 0.0, 1.0),
            ("left", HTLEFT, 0.0, 0.5),
        ];
        for (n, code, fx, fy) in zones {
            let r0 = win_rect(hwnd);
            // the points: 2 px in from the corner / side; a corner also 2 px in along each of its sides, near its reach
            let at = |ax: f32, ay: f32, inx: i32, iny: i32| {
                let x = if ax == 0.0 { r0.left + inx } else if ax == 1.0 { r0.right - 1 - inx } else { (r0.left + r0.right) / 2 };
                let y = if ay == 0.0 { r0.top + iny } else if ay == 1.0 { r0.bottom - 1 - iny } else { (r0.top + r0.bottom) / 2 };
                (x, y)
            };
            let mut spots = vec![at(fx, fy, 2, 2)];
            if fx != 0.5 && fy != 0.5 {
                spots.push(at(fx, fy, c - 4, 2));
                spots.push(at(fx, fy, 2, c - 4));
            }
            // (maximized, the screen's edge: a point inside it)
            for &(x, y) in &spots {
                mouse(x, y, MOUSE_EVENT_FLAGS(0));
                sleep(120);
                let cur = cursor_now();
                let want = if zoomed { None } else { Some(code) };
                let wc = unsafe { LoadCursorW(None, cursor_for(want.unwrap_or(HTCLIENT))).unwrap_or_default().0 as isize };
                let ok = if zoomed {
                    // no sizing arrow anywhere
                    ![IDC_SIZENWSE, IDC_SIZENESW, IDC_SIZEWE, IDC_SIZENS].iter().any(|&k| unsafe { LoadCursorW(None, k).unwrap_or_default().0 as isize } == cur)
                } else {
                    cur == wc
                };
                chk(&format!("REAL {state}: {n} at {},{} in: the cursor", x - r0.left, y - r0.top), ok, &format!("cursor {cur:x}, want {wc:x}"));
            }
            if zoomed {
                continue;
            }
            // a drag of 40 px out from the first spot
            let (x, y) = spots[0];
            let (dx, dy) = (if fx == 0.0 { -40 } else if fx == 1.0 { 40 } else { 0 }, if fy == 0.0 { -40 } else if fy == 1.0 { 40 } else { 0 });
            mouse(x, y, MOUSEEVENTF_LEFTDOWN);
            sleep(150);
            for i in 1..=10 {
                mouse(x + dx * i / 10, y + dy * i / 10, MOUSE_EVENT_FLAGS(0));
                sleep(25);
            }
            sleep(250);
            mouse(x + dx, y + dy, MOUSEEVENTF_LEFTUP);
            sleep(500);
            let r1 = win_rect(hwnd);
            let want = RECT {
                left: r0.left + if fx == 0.0 { dx } else { 0 },
                top: r0.top + if fy == 0.0 { dy } else { 0 },
                right: r0.right + if fx == 1.0 { dx } else { 0 },
                bottom: r0.bottom + if fy == 1.0 { dy } else { 0 },
            };
            let ok = (r1.left - want.left).abs() <= 2 && (r1.top - want.top).abs() <= 2 && (r1.right - want.right).abs() <= 2 && (r1.bottom - want.bottom).abs() <= 2;
            chk(&format!("REAL {state}: {n} dragged 40 px out: the window grew there"), ok, &format!("{r0:?} -> {r1:?}, want {want:?}"));
            // back to the size before
            unsafe {
                let _ = SetWindowPos(hwnd, None, r0.left, r0.top, r0.right - r0.left, r0.bottom - r0.top, SWP_NOZORDER);
            }
            sleep(400);
        }
        log(&format!("real mouse: {state} done"));
    }
    unsafe {
        let _ = ShowWindow(hwnd, SW_RESTORE);
    }
    mouse(home.x, home.y, MOUSE_EVENT_FLAGS(0));
    DONE.store(true, Ordering::Relaxed);
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let hwnd = HWND(v.t_hwnd() as _);
    if step == 1 {
        log(&format!("start ({})", if util::flag("--real-mouse") { "the real mouse" } else { "hidden" }));
        return Some(1.0);
    }
    if util::flag("--real-mouse") {
        if !S.with(|s| s.borrow().started) {
            S.with(|s| s.borrow_mut().started = true);
            let hw = hwnd.0 as isize;
            std::thread::spawn(move || real_thread(hw));
            return Some(1.0);
        }
        if !DONE.load(Ordering::Relaxed) {
            return Some(0.5);
        }
        return end(c);
    }
    let (look, size, sub) = S.with(|s| (s.borrow().look, s.borrow().size, s.borrow().sub));
    if look >= LOOKS.len() {
        return end(c);
    }
    match sub {
        0 => {
            if size == 0 {
                v.t_set_look(c, LOOKS[look]);
            }
            let (w, h) = SIZES[size];
            c.acts.push(Act::Call(Box::new(move |hw| unsafe {
                let _ = SetWindowPos(hw, None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            })));
            S.with(|s| s.borrow_mut().sub = 1);
            Some(if size == 0 { 1.5 } else { 0.6 })
        }
        _ => {
            let (w, h) = SIZES[size];
            hidden_checks(hwnd, &format!("{} {w}x{h}", LOOKS[look]));
            S.with(|s| {
                let mut s = s.borrow_mut();
                s.sub = 0;
                s.size += 1;
                if s.size >= SIZES.len() {
                    s.size = 0;
                    s.look += 1;
                }
            });
            Some(0.05)
        }
    }
}

fn end(c: &mut Ctx) -> Option<f64> {
    log(&format!("end: {} checks, {} FAILED", CHECKS.load(Ordering::Relaxed), BAD.load(Ordering::Relaxed)));
    util::log("test winedges end");
    c.acts.push(Act::Close);
    Some(30.0)
}
