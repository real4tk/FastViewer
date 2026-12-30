// Two screens and full screen (27 Dec 2026).
// Steps for `--test ops` (hidden):
//   toscreen <n>       the window dragged to the middle of screen n (1 = the main one), as Windows' own move sends it
//   gotoscreen <n>     moved there in one go, as Win+Shift+arrow does
//   screengone <n>     screen n counts as switched off from now on; screenback: all are there again
//   sides <max>        in full screen: one even dark colour left and right of the picture, no pixel more than <max> off
//   and in every state line: scr=, wscale=, wdip=, wrect=, pic=, fullfits=, hz=
// `--test fullflash --show --front [--on-screen n] [--mini-too]`: a visible test. F pressed slowly, fast and as fast as
//   it goes, while the screen is recorded frame by frame (Desktop Duplication). A plain sheet of ours lies right under
//   the window over the whole screen, so nothing of the user's is ever in a frame; the taskbar's strip is never saved.
//   Every frame must be the window as it is settled, or full screen as it is settled (their picture may be darker: the
//   fade from black; their controls may be half-way in or out). Anything else is a wrong frame: saved as wrong_*.png.
use crate::screens::{self, GONE, Screen};
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{Interface, w};

pub fn nth(n: usize) -> Option<Screen> {
    let gone = GONE.lock().unwrap().drain(..).collect::<Vec<_>>();
    let all = screens::all();
    *GONE.lock().unwrap() = gone;
    all.get(n.max(1) - 1).copied()
}
fn number(s: &Screen) -> usize {
    (1..9).find(|&n| nth(n).is_some_and(|q| q.mon == s.mon)).unwrap_or(0)
}
fn wrect(h: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut r);
    }
    r
}

/// The window's place, for the state line.
pub fn state(v: &Viewer, c: &Ctx) -> String {
    let h = c.hwnd;
    let r = wrect(h);
    let on = screens::of_window(h);
    let p = v.t_mini_box(c.ui);
    let t = |r: &RECT| format!("{},{},{},{}", r.left, r.top, r.right - r.left, r.bottom - r.top);
    format!(
        "scr={} picscr={} wscale={:.2} wdip={:.0}x{:.0} wrect={} pic={} fullfits={} hz={:.0} poster={}x{} exact={} bare={} region={} top={}",
        number(&on),
        number(&screens::of_rect(&p)),
        c.ui.scale,
        c.ui.w,
        c.ui.h,
        t(&r),
        t(&p),
        r == on.full,
        util::screen_hz(h.0 as isize),
        screens::largest().0,
        screens::largest().1,
        r == p,
        crate::window::t_frame(h).0,
        crate::window::t_frame(h).1,
        unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0
    )
}

/// The window as the screen really shows it (`--seen`); None when any other window lies over its screen.
fn seen_pixels(hwnd: HWND) -> Option<(Vec<u8>, i32, i32)> {
    use windows::Win32::Graphics::Gdi::*;
    if foreign(&screens::of_window(hwnd)) {
        return None;
    }
    unsafe {
        let r = wrect(hwnd);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let sdc = GetDC(None);
        let mdc = CreateCompatibleDC(Some(sdc));
        let bmp = CreateCompatibleBitmap(sdc, w, h);
        let old = SelectObject(mdc, bmp.into());
        let ok = BitBlt(mdc, 0, 0, w, h, Some(sdc), r.left, r.top, SRCCOPY).is_ok();
        SelectObject(mdc, old);
        let mut bi = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let n = GetDIBits(mdc, bmp, 0, h as u32, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mdc);
        ReleaseDC(None, sdc);
        (ok && n != 0).then_some((px, w, h))
    }
}

pub fn op(v: &mut Viewer, c: &mut Ctx, cmd: &str, rest: &[&str]) -> Option<String> {
    let n = rest.first().and_then(|s| s.parse::<f64>().ok()).unwrap_or(1.0);
    let hwnd = c.hwnd.0 as isize;
    Some(match cmd {
        "toscreen" => {
            let Some(s) = nth(n as usize) else { return Some("NO SPOT: that screen isn't there".into()) };
            // the middle of what is seen goes to the middle of that screen (or `toscreen 2 0.9 0.9`: another place)
            let f = |k: usize| rest.get(k).and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.5);
            let p = v.t_mini_box(c.ui);
            let to = (s.work.left + ((s.work.right - s.work.left) as f64 * f(1)) as i32, s.work.top + ((s.work.bottom - s.work.top) as f64 * f(2)) as i32);
            let (dx, dy) = (to.0 - (p.left + p.right) / 2, to.1 - (p.top + p.bottom) / 2);
            v.t_move_window(dx / 40, dy / 40, 40);
            format!("dragged by {dx},{dy}")
        }
        "gotoscreen" => {
            let Some(s) = nth(n as usize) else { return Some("NO SPOT: that screen isn't there".into()) };
            c.acts.push(Act::Call(Box::new(move |h| unsafe {
                let r = wrect(h);
                let _ = SetWindowPos(h, None, s.work.left + 60, s.work.top + 60, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
            })));
            "moved".into()
        }
        "screengone" | "screenback" => {
            let mut g = GONE.lock().unwrap();
            g.clear();
            drop(g);
            if cmd == "screengone" {
                let Some(s) = nth(n as usize) else { return Some("NO SPOT: that screen isn't there".into()) };
                GONE.lock().unwrap().push(s.mon);
            }
            unsafe {
                let _ = PostMessageW(Some(HWND(hwnd as _)), WM_DISPLAYCHANGE, WPARAM(32), LPARAM(0));
            }
            cmd.into()
        }
        // sizeby <hit code> <dx> <dy>: an edge or corner dragged, as Windows' own sizing loop sends it
        "sizeby" => {
            let f = |k: usize| rest.get(k).and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
            v.t_size_window(f(0) as u32, f(1), f(2));
            format!("edge {} by {},{}", f(0), f(1), f(2))
        }
        // minimize, restore: really, as the taskbar does it, without becoming the active window
        "minimize" | "restore" => {
            let how = if cmd == "minimize" { SW_SHOWMINNOACTIVE } else { SW_SHOWNOACTIVATE };
            c.acts.push(Act::Call(Box::new(move |h| unsafe {
                let _ = ShowWindow(h, how);
            })));
            cmd.into()
        }
        // pull <dx> <dy> <ms> [quick|f|esc]: in full screen, the top bar pressed, dragged by (dx, dy) pixels and let go, as the mouse
        // and Windows' own move do it (quick = let go while the window comes loose; f, esc = that key half-way). `--pull-old`:
        // what Windows did with the full-screen window then. `pulled [full]`: how it went
        "pull" => {
            let g = |k: usize, d: i32| rest.get(k).and_then(|s| s.parse::<i32>().ok()).unwrap_or(d);
            let (dx, dy, ms, how) = (g(0, 200), g(1, 200), g(2, 300), rest.get(3).copied().unwrap_or("").to_string());
            *PULL.lock().unwrap() = None;
            std::thread::spawn(move || {
                let r = unsafe { pull(HWND(hwnd as _), dx, dy, ms, &how) };
                *PULL.lock().unwrap() = Some(r);
            });
            "pull".into()
        }
        "pulled" => {
            let Some(p) = PULL.lock().unwrap().take() else { return Some("expect FAILED : the drag isn't done".into()) };
            let want = rest.first() == Some(&"full");
            let (now, full) = (wrect(c.hwnd), crate::window::is_full());
            let place = want || (now.left - p.at.0).abs() <= 2 && (now.top - p.at.1).abs() <= 2;
            let ok = p.why.is_empty() && p.pulls == 1 && p.refits == 0 && p.shapes == if want { 2 } else { 1 } && place && full == want && v.t_fullscreen() == want;
            format!("expect {} : pulled {p:?}; now {},{} {}x{} full {full}", if ok { "ok" } else { "FAILED" }, now.left, now.top, now.right - now.left, now.bottom - now.top)
        }
        // menuhasnt <text>: the open menu has no row with it
        "menuhasnt" => {
            let (rows, text) = (format!("{:?}", v.t_open_menu_rows(c.ui)), rest.join(" "));
            format!("expect {} : menuhasnt {text} in {rows}", if !rows.contains(&text) && rows.len() > 6 { "ok" } else { "FAILED" })
        }
        // minibtn [off]: the mini player button is there, can be pressed, and nothing in the top row overlaps or is cut off
        "minibtn" => {
            let (m, bad, names) = v.t_top_row(c.ui);
            let want = rest.first() != Some(&"off");
            let ok = m == if want { Some((true, true)) } else { None } && bad.is_empty();
            format!("expect {} : at {:.0} wide mini button {m:?}; {names}; {}", if ok { "ok" } else { "FAILED" }, c.ui.w, bad.join("; "))
        }
        // raise: a visible test beside the user's work: over the other windows, without the keyboard
        "raise" => {
            raise(c);
            "raised".into()
        }
        // sheet: a plain one of ours right under the window over its whole screen (visible tests)
        "sheet" => {
            static SH: std::sync::atomic::AtomicIsize = std::sync::atomic::AtomicIsize::new(0);
            let s = screens::of_window(c.hwnd);
            c.acts.push(Act::Call(Box::new(move |h| unsafe {
                if SH.load(Ordering::Relaxed) == 0 {
                    SH.store(sheet(h, &s), Ordering::Relaxed);
                }
                let _ = SetWindowPos(HWND(SH.load(Ordering::Relaxed) as _), Some(h), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            })));
            "sheet".into()
        }
        // strip: in full screen, where the taskbar would be, the screen shows this window (and whether it is the active one)
        "strip" => {
            let s = screens::of_window(c.hwnd);
            let Some((own, w, _)) = util::grab_pixels(c.hwnd) else { return Some("expect FAILED : no picture".into()) };
            let (h, y0) = (s.full.bottom - s.work.bottom, s.work.bottom - s.full.top);
            let (mut same, mut all, mut odd) = (0, 0, String::new());
            unsafe {
                use windows::Win32::Graphics::Gdi::*;
                let screen = GetDC(None);
                let dc = CreateCompatibleDC(Some(screen));
                let bmp = CreateCompatibleBitmap(screen, w, h.max(1));
                let was = SelectObject(dc, bmp.into());
                let _ = BitBlt(dc, 0, 0, w, h, Some(screen), s.full.left, s.work.bottom, SRCCOPY);
                for y in (0..h).step_by(5) {
                    for x in (0..w).step_by(7) {
                        let p = GetPixel(dc, x, y).0;
                        let i = (((y0 + y) * w + x) * 4) as usize;
                        all += 1;
                        let is = (p & 255).abs_diff(own[i + 2] as u32) < 12 && (p >> 8 & 255).abs_diff(own[i + 1] as u32) < 12 && (p >> 16 & 255).abs_diff(own[i] as u32) < 12;
                        same += is as i32;
                        if !is && odd.len() < 300 {
                            // (whose window lies there)
                            let mut b = [0u16; 64];
                            let n = GetClassNameW(GetAncestor(WindowFromPoint(POINT { x: s.full.left + x, y: s.work.bottom + y }), GA_ROOT), &mut b) as usize;
                            odd += &format!(" {x},{y}:{:06x}/{:02x}{:02x}{:02x} {}", p, own[i], own[i + 1], own[i + 2], String::from_utf16_lossy(&b[..n]));
                        }
                    }
                }
                SelectObject(dc, was);
                let _ = DeleteObject(bmp.into());
                let _ = DeleteDC(dc);
                ReleaseDC(None, screen);
            }
            let front = unsafe { GetForegroundWindow() == c.hwnd };
            unsafe {
                // (the taskbar of this screen: always on top or not, and before or behind this window)
                let mut h = GetTopWindow(None).unwrap_or_default();
                let (mut i, mut ours, mut said) = (0, -1, String::new());
                while !h.0.is_null() {
                    let mut b = [0u16; 64];
                    let n = GetClassNameW(h, &mut b) as usize;
                    let name = String::from_utf16_lossy(&b[..n]);
                    if h == c.hwnd {
                        ours = i;
                    }
                    if name.starts_with("Shell_") && name.ends_with("TrayWnd") {
                        said += &format!(" {name} #{i} topmost={};", GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0);
                    }
                    i += 1;
                    h = GetWindow(h, GW_HWNDNEXT).unwrap_or_default();
                }
                util::log(&format!("strip: this window #{ours};{said}"));
            }
            let want = rest.first() != Some(&"other");
            format!("expect {} : {same} of {all} points of the taskbar's strip show the picture; this window is the active one: {front};{odd}", if h > 0 && same * 100 >= all * 97 && front == want { "ok" } else { "FAILED" })
        }
        // shadow [off]: Windows' shadow lies round the window (on the sheet, as the screen shows it)
        "shadow" => {
            let r = v.t_mini_box(c.ui);
            let s = screens::of_window(c.hwnd);
            if foreign(&s) {
                return Some("expect FAILED : STOPPED: another window came over the test".into());
            }
            let at = |x: i32, y: i32| unsafe {
                use windows::Win32::Graphics::Gdi::*;
                let dc = GetDC(None);
                let p = GetPixel(dc, x, y).0;
                ReleaseDC(None, dc);
                ((p & 255) + (p >> 8 & 255) + (p >> 16 & 255)) as i32
            };
            let (mx, my) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
            let far = SHEET.iter().sum::<i32>();
            let near: Vec<i32> = [(r.left - 4, my), (r.right + 3, my), (mx, r.bottom + 4)].iter().map(|p| far - at(p.0, p.1)).collect();
            let want = rest.first() != Some(&"off");
            let ok = near.iter().all(|&d| if want { d > 15 } else { d.abs() < 6 });
            format!("expect {} : shadow {near:?} darker than the sheet at left, right, bottom", if ok { "ok" } else { "FAILED" })
        }
        "sides" => {
            let a = v.t_shape(c.ui);
            let Some((px, w, h)) = (if util::flag("--seen") { seen_pixels(c.hwnd) } else { util::grab_pixels(c.hwnd) }) else { return Some("expect FAILED : no picture".into()) };
            let half = ((h as f32 * a) / 2.0).ceil() as i32 + 3;
            let (l, r) = (w / 2 - half, w / 2 + half);
            // (one even colour: the look's own dark one, not always black)
            let (mut most, mut at) = (0u8, (0, 0));
            let base = [px[0], px[1], px[2]];
            // (`--seen`, beside the user's work: this window isn't the active one, the taskbar may lie over it)
            let s = screens::of_window(c.hwnd);
            let h2 = if util::flag("--seen") { h - (s.full.bottom - s.work.bottom) } else { h };
            for y in 0..h2 {
                for x in (0..l.max(0)).chain(r.min(w)..w) {
                    let i = ((y * w + x) * 4) as usize;
                    let m = (0..3).map(|k| px[i + k].abs_diff(base[k])).max().unwrap();
                    if m > most {
                        (most, at) = (m, (x, y));
                    }
                }
            }
            // (and it is solid: a see-through look has its full screen colour there, not what lies behind the window)
            let t = &c.ui.theme;
            let want = if t.window.a < 0.999 { t.full } else { t.window };
            let even = [want.b, want.g, want.r].iter().zip(base).all(|(a, b)| (a * 255.0 - b as f32).abs() <= 3.0);
            let ok = l > 50 && even && most as f64 <= n && base.iter().all(|&b| b < 48);
            format!("expect {} : beside the picture ({l} px each side of {w}x{h}) every pixel is {base:?}, at most {most} off (at {at:?})", if ok { "ok" } else { "FAILED" })
        }
        _ => return None,
    })
}

#[derive(Debug, Default)]
struct Pull {
    why: String,
    pulls: u32,
    refits: u32,
    /// How often the window got another size.
    shapes: u32,
    /// Where its top left corner should be.
    at: (i32, i32),
    loose_ms: f64,
}
static PULL: Mutex<Option<Pull>> = Mutex::new(None);
unsafe fn pull(h: HWND, dx: i32, dy: i32, ms: i32, how: &str) -> Pull {
    use crate::window::{PULLS, REFITS, TEST_POINTER};
    unsafe {
        let full = wrect(h);
        let s = screens::of_window(h).scale;
        let y0 = full.top + (15.0 * s) as i32;
        let lp = |x: i32, y: i32| LPARAM(((y & 0xFFFF) << 16 | (x & 0xFFFF)) as isize);
        let w = full.right - full.left;
        let Some(x0) = (30..70).map(|k| full.left + w * k / 100).find(|&x| SendMessageW(h, WM_NCHITTEST, None, Some(lp(x, y0))).0 as u32 == HTCAPTION) else {
            return Pull { why: "no top bar to take hold of".into(), ..Default::default() };
        };
        let (pulls, refits) = (PULLS.load(Ordering::Relaxed), REFITS.load(Ordering::Relaxed));
        let stop = Arc::new(AtomicBool::new(false));
        let (st, hh) = (stop.clone(), h.0 as isize);
        let first = (full.right - full.left, full.bottom - full.top);
        let watch = std::thread::spawn(move || {
            let size = || { let r = wrect(HWND(hh as _)); (r.right - r.left, r.bottom - r.top) };
            let (mut was, mut n) = (first, 0);
            while !st.load(Ordering::Relaxed) {
                let now = size();
                n += (now != was) as u32;
                was = now;
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            n
        });
        let old = util::flag("--pull-old");
        let set = |x: i32, y: i32, down: bool| *TEST_POINTER.lock().unwrap() = Some((x, y, down));
        set(x0, y0, true);
        let t0 = std::time::Instant::now();
        let (mut out, mut loose, mut moving) = (Pull::default(), None, false);
        if old {
            SendMessageW(h, WM_ENTERSIZEMOVE, None, None);
            moving = true;
        } else {
            SendMessageW(h, WM_NCLBUTTONDOWN, Some(WPARAM(HTCAPTION as usize)), Some(lp(x0, y0)));
        }
        let n = (ms / 8).max(1);
        let (mut px, mut py) = (x0, y0);
        for i in 1..=n {
            // (by the clock: a wait of 8 ms can take 15)
            std::thread::sleep(std::time::Duration::from_millis((i as u64 * 8).saturating_sub(t0.elapsed().as_millis() as u64)));
            let (x, y) = (x0 + dx * i / n, y0 + dy * i / n);
            set(x, y, how != "quick");
            if old {
                let _ = SetWindowPos(h, None, full.left + x - x0, full.top + y - y0, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            } else if loose.is_none() {
                let r = wrect(h);
                SendMessageW(h, WM_MOUSEMOVE, Some(WPARAM(1)), Some(lp(x - r.left, y - r.top)));
                if PULLS.load(Ordering::Relaxed) > pulls {
                    loose = Some((x, y));
                    out.loose_ms = t0.elapsed().as_secs_f64() * 1000.0;
                    if how == "quick" {
                        (px, py) = (x, y);
                        break;
                    }
                    SendMessageW(h, WM_ENTERSIZEMOVE, None, None);
                    moving = true;
                }
            } else {
                // (Windows' move: every step moves the window as far as the mouse went)
                let r = wrect(h);
                let _ = SetWindowPos(h, None, r.left + x - px, r.top + y - py, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
            }
            (px, py) = (x, y);
            if i == n / 2 && matches!(how, "f" | "esc") {
                SendMessageW(h, WM_KEYDOWN, Some(WPARAM(if how == "f" { 0x46 } else { 0x1B })), Some(LPARAM(1 | (crate::window::TEST_KEY as isize) << 25)));
            }
        }
        if moving {
            SendMessageW(h, WM_EXITSIZEMOVE, None, None);
        }
        std::thread::sleep(std::time::Duration::from_millis(150));
        stop.store(true, Ordering::Relaxed);
        *TEST_POINTER.lock().unwrap() = None;
        let r = wrect(h);
        let (cx, cy) = loose.map(|_| (px, py)).unwrap_or((x0, y0));
        out.at = (cx - ((r.right - r.left) as f64 * (x0 - full.left) as f64 / w as f64) as i32, cy - (y0 - full.top));
        out.pulls = PULLS.load(Ordering::Relaxed) - pulls;
        out.refits = REFITS.load(Ordering::Relaxed) - refits;
        out.shapes = watch.join().unwrap_or(99);
        out
    }
}

// ------------------------------------------------------------------------------------------- the recorder
use crate::vtest_pace::{Cam, STEP, watch_active, watch_foreign};
/// The sheet's colour (r, g, b): in none of the test's pictures.
const SHEET: [i32; 3] = [200, 40, 180];

#[derive(Clone)]
struct Look {
    /// What of the screen this state covers (screen pixels), its picture samples (the lowest and highest seen).
    name: &'static str,
    at: RECT,
    full: bool,
    lo: Vec<[u8; 3]>,
    hi: Vec<[u8; 3]>,
}
#[derive(Default)]
struct Rec {
    trouble: Option<String>,
    ready: bool,
    /// The settled looks, and which one the frames now belong to while they are being learnt.
    looks: Vec<Look>,
    learn: Option<(&'static str, RECT, bool)>,
    judge: bool,
    frames: u64,
    missed: u64,
    wrong: u64,
    /// Another window came over the test, or the mouse was moved: stopped at once.
    broken_off: Option<&'static str>,
    said: Vec<String>,
    runs: Vec<(String, u128, u128, u32)>,
    t0: Option<std::time::Instant>,
    at_ms: Vec<u128>,
    tag: String,
    count: std::collections::BTreeMap<String, (u64, u64)>,
}
struct Run {
    scr: Screen,
    rec: Arc<Mutex<Rec>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    plan: Vec<(&'static str, f64)>,
    at: usize,
    sheet: isize,
    presses: u32,
    mouse: (i32, i32),
}
static RUN: Mutex<Option<Run>> = Mutex::new(None);

pub unsafe fn sheet(under: HWND, s: &Screen) -> isize {
    unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
        unsafe { if m == WM_MOUSEACTIVATE { LRESULT(MA_NOACTIVATE as isize) } else { DefWindowProcW(h, m, w, l) } }
    }
    unsafe {
        let col = COLORREF((SHEET[2] as u32) << 16 | (SHEET[1] as u32) << 8 | SHEET[0] as u32);
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), lpszClassName: w!("FastViewer2Sheet"), hbrBackground: windows::Win32::Graphics::Gdi::CreateSolidBrush(col), ..Default::default() };
        RegisterClassW(&wc);
        let r = s.full;
        let h = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, w!("FastViewer2Sheet"), w!(""), WS_POPUP, r.left, r.top, r.right - r.left, r.bottom - r.top, None, None, None, None).unwrap_or_default();
        let _ = SetWindowPos(h, Some(under), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        h.0 as isize
    }
}

/// Another program's window over the test (the user came back, something popped up): nothing is judged or kept then.
pub fn foreign(scr: &Screen) -> bool {
    let (w, h) = (scr.work.right - scr.work.left, scr.work.bottom - scr.work.top);
    let me = unsafe { windows::Win32::System::Threading::GetCurrentProcessId() };
    (0..96).any(|i| unsafe {
        let p = POINT { x: scr.work.left + w * (2 * (i % 12) + 1) / 24, y: scr.work.top + h * (2 * (i / 12) + 1) / 16 };
        let mut pid = 0;
        let h = WindowFromPoint(p);
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid != me {
            let mut b = [0u16; 64];
            let n = GetClassNameW(h, &mut b) as usize;
            *OVER.lock().unwrap() = format!("process {pid}, {} at {},{}", String::from_utf16_lossy(&b[..n]), p.x, p.y);
        }
        pid != me
    })
}
/// The last window of another program seen over the test (its process and kind only).
/// How often the taskbar lay before a settled full screen.
static BAR: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
pub static OVER: Mutex<String> = Mutex::new(String::new());
pub fn cursor() -> (i32, i32) {
    let mut p = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut p);
    }
    (p.x, p.y)
}

fn near(p: [u8; 3], q: [i32; 3], tol: i32) -> bool {
    (0..3).all(|k| (p[k] as i32 - q[k]).abs() <= tol)
}
/// Where a frame isn't this look (for the log): the box of those points, and the one that is furthest off.
fn off_where(l: &Look, px: &[[u8; 3]], cols: usize, scr: &Screen) -> String {
    let (mut b, mut worst) = ([usize::MAX, usize::MAX, 0, 0], (0, String::new()));
    for (i, p) in px.iter().enumerate() {
        let d = (0..3).map(|k| p[k] as i32 - l.hi[i][k] as i32).max().unwrap();
        let (x, y) = (i % cols * STEP, i / cols * STEP);
        let (gx, gy) = (x as i32 + scr.full.left, y as i32 + scr.full.top);
        if d > 14 && gx >= l.at.left + 10 && gx < l.at.right - 10 && gy >= l.at.top + 10 && gy < l.at.bottom - 10 {
            b = [b[0].min(x), b[1].min(y), b[2].max(x), b[3].max(y)];
            if d > worst.0 {
                worst = (d, format!("at {x},{y} it is {p:?}, settled {:?} to {:?}", l.lo[i], l.hi[i]));
            }
        }
    }
    format!("points {},{} to {},{}; {}", b[0], b[1], b[2], b[3], worst.1)
}
/// How many of the samples can't belong to this look.
fn off(l: &Look, px: &[[u8; 3]], cols: usize, scr: &Screen) -> usize {
    let (mut bad, sh) = (0, 48);
    let grown = RECT { left: l.at.left - sh, top: l.at.top - sh, right: l.at.right + sh, bottom: l.at.bottom + sh };
    let has = |r: &RECT, x: i32, y: i32| x >= r.left && x < r.right && y >= r.top && y < r.bottom;
    for (i, &p) in px.iter().enumerate() {
        let (x, y) = (scr.full.left + ((i % cols) * STEP) as i32, scr.full.top + ((i / cols) * STEP) as i32);
        if (!l.full || util::flag("--aside")) && !inside(&scr.work, x, y) {
            continue; // (the taskbar)
        }
        let ok = if has(&l.at, x, y) {
            // (its own edge: rounded corners)
            let edge = !l.full && (x < l.at.left + 10 || y < l.at.top + 10 || x >= l.at.right - 10 || y >= l.at.bottom - 10);
            edge || (0..3).all(|k| (p[k] as i32) <= l.hi[i][k] as i32 + 14)
        } else {
            has(&grown, x, y) || near(p, SHEET, 6)
        };
        bad += !ok as usize;
    }
    bad
}

fn record(scr: Screen, out: String, stop: Arc<AtomicBool>, rec: Arc<Mutex<Rec>>) -> windows::core::Result<()> {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    }
    let mut cam = Cam::new(&scr)?;
    let other = watch_foreign(scr, stop.clone());
    let t0 = std::time::Instant::now();
    // (written at the end, and only when nothing came over the test: another window is never saved)
    let mut keep: Vec<(u128, Vec<[u8; 3]>)> = Vec::new();
    let mut last_wrong = u64::MAX - 1;
    rec.lock().unwrap().t0 = Some(t0);
    while !stop.load(Ordering::Relaxed) {
        let (shot, quiet) = cam.next()?;
        if quiet {
            rec.lock().unwrap().ready = true;
        }
        let Some(shot) = shot else { continue };
        let mut r = rec.lock().unwrap();
        if other.load(Ordering::Relaxed) {
            if r.learn.is_some() || r.judge {
                r.broken_off = Some("another window came over the test");
            }
            continue;
        }
        let (px, cols) = (shot.px, cam.cols);
        r.ready = true;
        if let Some((name, box_, full)) = r.learn {
            match r.looks.iter_mut().find(|l| l.name == name) {
                Some(l) => {
                    for (i, p) in px.iter().enumerate() {
                        for k in 0..3 {
                            l.lo[i][k] = l.lo[i][k].min(p[k]);
                            l.hi[i][k] = l.hi[i][k].max(p[k]);
                        }
                    }
                }
                None => r.looks.push(Look { name, at: box_, full, lo: px.clone(), hi: px.clone() }),
            }
        }
        if r.judge {
            r.frames += 1;
            r.missed += shot.missed;
            let tag = r.tag.clone();
            r.count.entry(tag.clone()).or_default().0 += 1;
            let best = r.looks.iter().map(|l| (off(l, &px, cols, &scr), l.name)).min().unwrap_or((usize::MAX, "-"));
            // (a few points: a cursor, one glyph)
            if best.0 > px.len() / 700 {
                r.wrong += 1;
                r.count.entry(tag.clone()).or_default().1 += 1;
                let ms = t0.elapsed().as_millis();
                let judged = r.frames;
                let tag2 = tag.clone();
                match r.runs.last_mut() {
                    Some(l) if judged == last_wrong + 1 => (l.2, l.3) = (ms, l.3 + 1),
                    _ => r.runs.push((tag2, ms, ms, 1)),
                }
                last_wrong = judged;
                let place = r.looks.iter().find(|l| l.name == best.1).map(|l| off_where(l, &px, cols, &scr)).unwrap_or_default();
                r.said.push(format!("{ms} ms ({tag}): {:.1} % of the screen isn't the {} state; {place}", best.0 as f64 * 100.0 / px.len() as f64, best.1));
                if keep.len() < 24 {
                    keep.push((ms, px));
                }
            }
        }
    }
    if rec.lock().unwrap().broken_off.is_none() {
        let names: Vec<(String, Vec<[u8; 3]>)> = keep.iter().enumerate().map(|(n, (ms, px))| (format!("wrong_{:02}_{ms}", n + 1), px.clone())).collect();
        let looks = rec.lock().unwrap().looks.clone();
        for (name, px) in names.iter().chain(&looks.iter().flat_map(|l| [(format!("look_{}_dark", l.name), l.lo.clone()), (format!("look_{}_light", l.name), l.hi.clone())]).collect::<Vec<_>>()) {
            let mut b = vec![255u8; px.len() * 4];
            for (i, p) in px.iter().enumerate() {
                let (x, y) = (scr.full.left + ((i % cam.cols) * STEP) as i32, scr.full.top + ((i / cam.cols) * STEP) as i32);
                let p = if inside(&scr.work, x, y) { *p } else { [90, 90, 90] };
                b[i * 4..][..3].copy_from_slice(&[p[2], p[1], p[0]]);
            }
            crate::vtest_flash::save_png(&format!("{out}\\{name}.png"), &b, cam.cols, cam.rows);
        }
    }
    Ok(())
}
/// A point of the small picture (8 x 8 pixels) that lies wholly in it.
fn inside(r: &RECT, x: i32, y: i32) -> bool {
    x >= r.left && x + STEP as i32 <= r.right && y >= r.top && y + STEP as i32 <= r.bottom
}

/// `--aside`: a visible test beside the user's own work: it never becomes the active window (window.rs `quiet_window`).
/// Windows opens such a window under the others: it is put on top of them, without the keyboard.
pub fn raise(c: &mut Ctx) {
    let (aside, front) = (util::flag("--aside"), util::flag("--front"));
    if !aside && !front {
        return;
    }
    c.acts.push(Act::Call(Box::new(move |h| unsafe {
        if front && GetForegroundWindow() != h {
            // (a program that had no input may not come to the front by itself: a mouse move of 0,0 is one)
            use windows::Win32::UI::Input::KeyboardAndMouse::*;
            let i = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dwFlags: MOUSEEVENTF_MOVE, ..Default::default() } } };
            SendInput(&[i], std::mem::size_of::<INPUT>() as i32);
            let _ = SetForegroundWindow(h);
            util::log(&format!("front: this window is the active one: {}", GetForegroundWindow() == h));
        }
        for z in [HWND_TOPMOST, HWND_NOTOPMOST] {
            let _ = SetWindowPos(h, Some(z), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
    })));
}
/// A taskbar on the window's screen lies before it (always on top, or higher up).
pub fn taskbar_over(hwnd: HWND) -> bool {
    let scr = screens::of_window(hwnd);
    unsafe {
        let mut h = GetTopWindow(None).unwrap_or_default();
        while !h.0.is_null() && h != hwnd {
            let mut b = [0u16; 64];
            let n = GetClassNameW(h, &mut b) as usize;
            if matches!(String::from_utf16_lossy(&b[..n]).as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") && screens::of_window(h).mon == scr.mon {
                return true;
            }
            h = GetWindow(h, GW_HWNDNEXT).unwrap_or_default();
        }
    }
    false
}
/// The mouse was moved: the user is back (`--aside`: only when it comes to the test's screen).
pub fn mouse_check(scr: &Screen, from: (i32, i32), f: impl FnOnce()) {
    let now = cursor();
    let moved = (now.0 - from.0).abs() + (now.1 - from.1).abs() > 3;
    let here = now.0 >= scr.full.left && now.0 < scr.full.right && now.1 >= scr.full.top && now.1 < scr.full.bottom;
    if moved && (here || !util::flag("--aside")) {
        f();
    }
}
pub fn say_active(test: &str) {
    use crate::vtest_pace::ACTIVE;
    let (n, ours) = (ACTIVE.0.load(Ordering::Relaxed), ACTIVE.1.load(Ordering::Relaxed));
    if util::flag("--aside") {
        util::log(&format!("test {test}: {} the active window was looked at {n} times: {ours} times ours", if ours == 0 && n > 50 { "ok" } else { "FAILED" }));
    }
}

fn log(s: &str) {
    util::log(&format!("test fullflash: {s}"));
}

/// `--test fullflash`.
pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let hwnd = c.hwnd;
    if step == 1 {
        if !v.t_shown_is_cur() || v.t_listing() {
            return None;
        }
        let n = util::arg("--on-screen").and_then(|s| s.parse().ok()).unwrap_or(1usize);
        let Some(s) = nth(n) else {
            log("that screen isn't there FAIL");
            util::log("test fullflash end");
            c.acts.push(Act::Close);
            return Some(10.0);
        };
        let (w, h) = ((1000.0 * s.scale) as i32, (720.0 * s.scale) as i32);
        let at = (s.work.left + (s.work.right - s.work.left - w) / 2, s.work.top + (s.work.bottom - s.work.top - h) / 2);
        c.acts.push(Act::Call(Box::new(move |h_| unsafe {
            let _ = SetWindowPos(h_, None, at.0, at.1, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        })));
        let rec = Arc::new(Mutex::new(Rec::default()));
        let stop = Arc::new(AtomicBool::new(false));
        raise(c);
        watch_active(stop.clone());
        let sh = unsafe { sheet(hwnd, &s) };
        let out = util::arg("--out").unwrap_or_else(|| ".".into());
        let (r2, s2) = (rec.clone(), stop.clone());
        let thread = std::thread::Builder::new()
            .name("screen recorder".into())
            .spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(700));
                if let Err(e) = record(s, out, s2, r2.clone()) {
                    r2.lock().unwrap().trouble = Some(format!("{e:?}"));
                }
            })
            .ok();
        let mini = util::flag("--mini-too");
        // every settled state with its controls in, half-way and out; then the presses
        let mut plan = vec![("under", 1.6)];
        let learn = |plan: &mut Vec<(&'static str, f64)>, what| plan.extend([("bars", 0.9), (what, 0.3), ("nobars", 1.2), ("bars", 0.9), ("nobars", 1.2), ("done", 0.1)]);
        learn(&mut plan, "learn window");
        plan.push(("full", 1.6));
        learn(&mut plan, "learn full");
        plan.push(("full", 1.4));
        if mini {
            plan.push(("mini", 1.6));
            learn(&mut plan, "learn mini");
            plan.push(("mini", 1.4));
        }
        plan.push(("judge", 0.1));
        for (tag, wait, times) in [("slow", 0.8, 10), ("fast", 0.12, 24), ("as fast as it goes", 0.02, 40)] {
            plan.push((tag, 0.05));
            plan.extend((0..times).map(|_| ("full", wait)));
            plan.push(("rest", 1.0));
        }
        plan.push(("controls in", 0.05));
        for _ in 0..4 {
            plan.extend([("bars", 0.5), ("full", 0.5), ("nobars", 0.5)]);
        }
        if mini {
            for (tag, wait, times) in [("mini slow", 0.9, 8), ("mini fast", 0.15, 12)] {
                plan.push((tag, 0.05));
                plan.extend((0..times).map(|_| ("mini", wait)));
                plan.push(("rest", 1.0));
            }
            plan.push(("full and mini", 0.05));
            for _ in 0..4 {
                plan.extend([("mini", 0.7), ("full", 0.7), ("mini", 0.7), ("mini", 0.7)]);
            }
        }
        plan.push(("rest", 0.8));
        log(&format!("screen {n}: {}x{} at {:.0} %, {} Hz, {}", s.full.right - s.full.left, s.full.bottom - s.full.top, s.scale * 100.0, util::monitor_hz(s.mon), v.t_cur_name()));
        *RUN.lock().unwrap() = Some(Run { scr: s, rec, stop, thread, plan, at: 0, sheet: sh, presses: 0, mouse: cursor() });
        return Some(0.5);
    }
    let mut g = RUN.lock().unwrap();
    let Some(r) = g.as_mut() else { return Some(10.0) };
    mouse_check(&r.scr, r.mouse, || r.rec.lock().unwrap().broken_off = Some("the mouse was moved"));
    let off = r.rec.lock().unwrap().broken_off;
    if off.is_some() || r.at >= r.plan.len() {
        r.stop.store(true, Ordering::Relaxed);
        if let Some(t) = r.thread.take() {
            let _ = t.join();
        }
        unsafe {
            let _ = DestroyWindow(HWND(r.sheet as _));
        }
        let s = r.rec.lock().unwrap();
        for t in s.said.iter().take(30) {
            log(&format!("  wrong frame at {t}"));
        }
        // (the wrong ones that follow each other, with the presses: how long each lasted)
        log(&format!("wrong from-to ms: {}", s.runs.iter().map(|(t, a, b, n)| format!("{t} {a}-{b} ({n})")).collect::<Vec<_>>().join(", ")));
        log(&format!("changes at ms: {}", s.at_ms.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(" ")));
        log(&format!("{}", s.count.iter().map(|(k, (n, b))| format!("{k}: {n} frames, {b} wrong")).collect::<Vec<_>>().join("; ")));
        if let Some(w) = s.broken_off {
            log(&format!("STOPPED: {w} ({})", OVER.lock().unwrap()));
        }
        let ok = s.broken_off.is_none() && s.trouble.is_none() && s.ready && s.frames > 100 && s.wrong == 0 && (BAR.load(Ordering::Relaxed) == 0 || util::flag("--aside"));
        log(&format!("the taskbar lay before the full screen {} times", BAR.load(Ordering::Relaxed)));
        log(&format!("{} presses, {} frames judged, {} missed by the recorder, {} wrong{}: {}", r.presses, s.frames, s.missed, s.wrong, s.trouble.as_ref().map(|t| format!(", the recorder failed: {t}")).unwrap_or_default(), if ok { "all ok" } else { "FAIL" }));
        drop(s);
        say_active("fullflash");
        *g = None;
        util::log("test fullflash end");
        c.acts.push(Act::Close);
        return Some(10.0);
    }
    let (what, wait) = r.plan[r.at];
    r.at += 1;
    match what {
        "under" => {
            // (the sheet right under the window again: it was made before the window came to the front)
            raise(c);
            let sh = r.sheet;
            c.acts.push(Act::Call(Box::new(move |h| unsafe {
                let _ = SetWindowPos(HWND(sh as _), Some(h), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            })));
        }
        "full" | "mini" => {
            r.presses += 1;
            if crate::window::is_full() && taskbar_over(c.hwnd) {
                BAR.fetch_add(1, Ordering::Relaxed);
            }
            let mut q = r.rec.lock().unwrap();
            let ms = q.t0.map(|t| t.elapsed().as_millis()).unwrap_or(0);
            q.at_ms.push(ms);
            drop(q);
            v.t_act(c, what);
        }
        "bars" => v.t_bars(c.ui, true),
        "nobars" => v.t_bars(c.ui, false),
        "learn window" | "learn full" | "learn mini" => {
            // (learnt with the taskbar before it, no later frame with it would count as wrong)
            if what == "learn full" && taskbar_over(c.hwnd) {
                BAR.fetch_add(1, Ordering::Relaxed);
            }
            let b = v.t_mini_box(c.ui);
            r.rec.lock().unwrap().learn = Some((&what[6..], b, what == "learn full"));
            // (a settled picture sends no frame: something must change)
            c.ui.base_dirty = true;
        }
        "done" => r.rec.lock().unwrap().learn = None,
        "judge" => {
            let mut s = r.rec.lock().unwrap();
            s.judge = true;
            let l: Vec<&str> = s.looks.iter().map(|l| l.name).collect();
            log(&format!("learnt: {l:?}"));
        }
        "rest" => {}
        tag => r.rec.lock().unwrap().tag = tag.into(),
    }
    Some(wait)
}
