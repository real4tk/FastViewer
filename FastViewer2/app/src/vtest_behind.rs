// `--test behindreal` (5 Dec 2026, the user's stale glass): a VISIBLE test (real screen; only in the batch the user
// said yes to). Does the see-through glass show what is behind the window NOW, without the window moving? A test
// window ("sheet", plain colours, painted by its own thread) lies behind the viewer; it changes colour, a second
// window opens / comes forward / closes behind the viewer, the sheet "scrolls" (a colour edge moving down), the viewer
// is minimized and restored. After each change the glass beside the picture is read from the screen until it shows the
// new colour (or 1.5 s: STALE), and the 8 px border band just outside the window (left, bottom, right, round the
// rounded corners, seen on a real screen) must show what is behind it now, no dark or stale strip.
// `--backdrop N` picks the way the glass is made (backdrop.rs); with the live glass (5) the window is left out of
// screen captures, so the glass is read from the live glass itself (the probe) and the borders show the sheet anyway.
// `--mini`: the mini player (5 Dec report: the same stale-glass problem in the mini player): the picture fills it, so
// its glass is the band of resize borders round the picture; that band is what is read.
//   tests\visible-behind.sh
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicIsize, AtomicU32, Ordering};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

const GREEN: u32 = 40 | 200 << 8 | 60 << 16;
const MAGENTA: u32 = 200 | 40 << 8 | 200 << 16;
const RED: u32 = 230 | 40 << 8 | 30 << 16;

static SHEET_A: AtomicIsize = AtomicIsize::new(0);
static SHEET_B: AtomicIsize = AtomicIsize::new(0);
static SHEET_C: AtomicIsize = AtomicIsize::new(0);
/// D: a page drawn by the graphics card (a flip-model swap chain, as browsers draw), normal or full screen.
static SHEET_D: AtomicIsize = AtomicIsize::new(0);
/// 0 hidden, 1 normal (round the viewer), 2 full screen (the whole monitor); D_GEN counts the orders.
static D_STATE: AtomicU32 = AtomicU32::new(0);
static D_COL: AtomicU32 = AtomicU32::new(0);
static D_GEN: AtomicU32 = AtomicU32::new(0);
static D_DONE_GEN: AtomicU32 = AtomicU32::new(0);
static D_QUIT: AtomicBool = AtomicBool::new(false);
const WHITE: u32 = 0xffffff;
static A_COL: AtomicU32 = AtomicU32::new(GREEN);
static A_TOP: AtomicU32 = AtomicU32::new(MAGENTA);
static A_SPLIT: AtomicI32 = AtomicI32::new(-1);
static DONE: AtomicBool = AtomicBool::new(false);
static STARTED: AtomicBool = AtomicBool::new(false);

fn log(s: &str) {
    util::log(&format!("test behindreal: {s}"));
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Cls {
    Green,
    Magenta,
    Red,
    Dark,
    Grey,
    Other,
}

fn class(c: u32) -> Cls {
    let (r, g, b) = ((c & 0xff) as i32, (c >> 8 & 0xff) as i32, (c >> 16 & 0xff) as i32);
    if r.max(g).max(b) < 55 {
        Cls::Dark
    } else if g > r + 25 && g > b + 25 {
        Cls::Green
    } else if r > g + 25 && b > g + 25 {
        Cls::Magenta
    } else if r > g + 25 && r > b + 25 {
        Cls::Red
    } else {
        if r.max(g).max(b) - r.min(g).min(b) < 25 { Cls::Grey } else { Cls::Other }
    }
}

fn want_of(col: u32) -> Cls {
    class(col)
}

extern "system" fn sheet_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match m {
            WM_ERASEBKGND => LRESULT(1),
            WM_PAINT => {
                let mut ps = PAINTSTRUCT::default();
                let dc = BeginPaint(h, &mut ps);
                let mut r = RECT::default();
                let _ = GetClientRect(h, &mut r);
                let fill = |r: &RECT, c: u32| {
                    let br = CreateSolidBrush(COLORREF(c));
                    FillRect(dc, r, br);
                    let _ = DeleteObject(br.into());
                };
                if h.0 as isize == SHEET_B.load(Ordering::Relaxed) {
                    fill(&r, RED);
                } else {
                    let split = A_SPLIT.load(Ordering::Relaxed);
                    if split >= 0 {
                        fill(&RECT { bottom: split.min(r.bottom), ..r }, A_TOP.load(Ordering::Relaxed));
                        fill(&RECT { top: split.min(r.bottom), ..r }, A_COL.load(Ordering::Relaxed));
                    } else {
                        fill(&r, A_COL.load(Ordering::Relaxed));
                    }
                }
                let _ = EndPaint(h, &ps);
                LRESULT(0)
            }
            WM_DESTROY => {
                if h.0 as isize == SHEET_A.load(Ordering::Relaxed) {
                    PostQuitMessage(0);
                }
                LRESULT(0)
            }
            _ => DefWindowProcW(h, m, wp, lp),
        }
    }
}

/// The sheets' own thread: they paint at once whatever the viewer is doing.
fn sheets_thread(our: isize, r: RECT) {
    unsafe {
        let inst = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW { lpfnWndProc: Some(sheet_proc), hInstance: inst.into(), lpszClassName: w!("FV2Behind"), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() };
        RegisterClassW(&wc);
        let (w, h) = (r.right - r.left, r.bottom - r.top);
        let ex = WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW;
        let a = CreateWindowExW(ex, w!("FV2Behind"), w!("FastViewer test sheet A"), WS_POPUP | WS_VISIBLE, r.left - 150, r.top - 100, w + 600, h + 250, None, None, Some(inst.into()), None).unwrap_or_default();
        SHEET_A.store(a.0 as isize, Ordering::Relaxed);
        // (B covers the left border band and the bottom-left corner well inside it, so the strip there must turn red)
        let b = CreateWindowExW(ex, w!("FV2Behind"), w!("FastViewer test sheet B"), WS_POPUP, r.left - 120, r.top + 40, 480, h + 80, None, None, Some(inst.into()), None).unwrap_or_default();
        SHEET_B.store(b.0 as isize, Ordering::Relaxed);
        // C: a tiny window in the screen's top-left corner that can take the focus (FastViewer losing and getting
        // back the focus, as Alt+Tab does: the user's corner bars) without covering anything of the viewer
        let c = CreateWindowExW(WS_EX_TOOLWINDOW, w!("FV2Behind"), w!("FastViewer test focus"), WS_POPUP | WS_VISIBLE, 0, 0, 8, 8, None, None, Some(inst.into()), None).unwrap_or_default();
        SHEET_C.store(c.0 as isize, Ordering::Relaxed);
        let _ = SetWindowPos(a, Some(HWND(our as _)), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        STARTED.store(true, Ordering::Relaxed);
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

fn repaint(h: isize) {
    unsafe {
        let h = HWND(h as _);
        let _ = InvalidateRect(Some(h), None, false);
        let _ = UpdateWindow(h);
    }
}

fn pixel(x: i32, y: i32) -> u32 {
    unsafe {
        let dc = GetDC(None);
        let c = GetPixel(dc, x, y).0;
        ReleaseDC(None, dc);
        c
    }
}

pub(crate) fn client(h: HWND) -> RECT {
    unsafe {
        let mut r = RECT::default();
        let _ = GetClientRect(h, &mut r);
        let mut o = POINT::default();
        let _ = ClientToScreen(h, &mut o);
        RECT { left: o.x, top: o.y, right: o.x + r.right, bottom: o.y + r.bottom }
    }
}

struct Run {
    our: HWND,
    live: bool,
    /// The mini player (`--mini`): the picture fills the window; its glass is the band of resize borders round it.
    mini: bool,
    checks: u32,
    stale: u32,
    worst: f64,
    edges: u32,
    edge_bad: u32,
    b_on: bool,
    fs_checks: u32,
    fs_stale: u32,
    fs_worst: f64,
    flicker: u32,
}

impl Run {
    /// The glass beside the picture: its screen place (and client place for the live glass's probe).
    fn g(&self) -> (i32, i32) {
        let r = client(self.our);
        if self.mini {
            // the left border, 3 px out from the picture
            return (r.left - 3, r.top + (r.bottom - r.top) * 35 / 100);
        }
        (r.left + 40, r.top + (r.bottom - r.top) * 35 / 100)
    }

    fn read_g(&self) -> u32 {
        // (the live glass's probe is inside the picture's area; the mini player's glass is outside it: the screen)
        if self.live && !self.mini {
            crate::backdrop::probe().0
        } else {
            let (x, y) = self.g();
            pixel(x, y)
        }
    }

    /// Waits until the glass shows `want` (read every ~4 ms, at most 1.5 s from `t0`).
    fn expect(&mut self, what: &str, want: u32, t0: Instant) -> Option<f64> {
        let wc = want_of(want);
        let n0 = crate::backdrop::probe().1;
        let mut last = 0;
        loop {
            let c = self.read_g();
            last = c;
            // (the live glass: only a picture handed over after the change counts)
            let fresh = !self.live || self.mini || crate::backdrop::probe().1 != n0;
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            if fresh && class(c) == wc {
                self.checks += 1;
                self.worst = self.worst.max(ms);
                log(&format!("{what}: live, the glass followed in {ms:.0} ms"));
                return Some(ms);
            }
            if ms > 1500.0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        self.checks += 1;
        self.stale += 1;
        log(&format!("{what}: STALE, after 1.5 s the glass still shows {:?} ({last:06x}), not {wc:?}", class(last)));
        None
    }

    /// What the sheets really show at a screen point now (sheet B where it is in front, else sheet A's colour).
    fn truth(&self, x: i32, y: i32) -> u32 {
        if D_STATE.load(Ordering::Relaxed) > 0 {
            let mut dr = RECT::default();
            unsafe {
                let _ = GetWindowRect(HWND(SHEET_D.load(Ordering::Relaxed) as _), &mut dr);
            }
            if x >= dr.left && x < dr.right && y >= dr.top && y < dr.bottom {
                return D_COL.load(Ordering::Relaxed);
            }
        }
        if self.b_on {
            let mut br = RECT::default();
            unsafe {
                let _ = GetWindowRect(HWND(SHEET_B.load(Ordering::Relaxed) as _), &mut br);
            }
            if x >= br.left && x < br.right && y >= br.top && y < br.bottom {
                return RED;
            }
        }
        A_COL.load(Ordering::Relaxed)
    }

    /// The points of the band seen on a real screen (5 Dec: a thin strip just
    /// outside the window's left and bottom edge and round its rounded corners): the whole resize-border band between
    /// the window rectangle and the visible window, its inner, middle and outer pixel, on the left (25 / 50 / 75 %),
    /// the bottom (55 / 80 %) and the right, its two bottom corners, and the pixels of the window rectangle that the
    /// rounded corners leave out (only where the window's region really leaves them out).
    fn band_points(&self) -> Vec<(String, i32, i32)> {
        let c = client(self.our);
        let mut wr = RECT::default();
        unsafe {
            let _ = GetWindowRect(self.our, &mut wr);
        }
        let (w, h) = (c.right - c.left, c.bottom - c.top);
        // (the visible window is the client area; up to 8 px outside it, whether a frame is there or not)
        let (bl, bb) = ((c.left - wr.left).max(8), (wr.bottom - c.bottom).max(8));
        let mut v = Vec::new();
        for f in [25, 50, 75] {
            for k in [1, 2, 4, 8] {
                v.push((format!("left {k} px out at {f} %"), c.left - k, c.top + h * f / 100));
            }
        }
        for f in [55, 80] {
            for k in [1, 2, 4, 8] {
                v.push((format!("bottom {k} px out at {f} %"), c.left + w * f / 100, c.bottom - 1 + k));
            }
        }
        for k in [1, 4, 8] {
            v.push((format!("right {k} px out"), c.right - 1 + k, c.top + h / 2));
        }
        v.push(("bottom-left corner of the border".into(), c.left - 2, c.bottom + 1));
        v.push(("bottom-left corner of the border, outer".into(), c.left - bl, c.bottom - 1 + bb));
        v.push(("bottom-right corner of the border".into(), c.right + 1, c.bottom + 1));
        // the corners the rounded region leaves out (window coordinates for the region)
        unsafe {
            let rgn = CreateRectRgn(0, 0, 0, 0);
            if GetWindowRgn(self.our, rgn) != GDI_REGION_TYPE(0) {
                for (name, x, y) in [("bottom-left corner, outside the round", c.left, c.bottom - 1), ("bottom-right corner, outside the round", c.right - 1, c.bottom - 1)] {
                    if !PtInRegion(rgn, x - wr.left, y - wr.top).as_bool() {
                        v.push((name.into(), x, y));
                    }
                }
            }
            let _ = DeleteObject(rgn.into());
        }
        v
    }

    /// The border band just outside the window shows what is behind it NOW: the same colour as the sheet there and
    /// not darker (a dark or stale strip fails), read every ~4 ms until it does or 1.5 s. A grab of the bottom-left
    /// corner (64 x 64 px) goes to --out as edge-NN.
    fn edges(&mut self, what: &str) {
        let t0 = Instant::now();
        let pts = self.band_points();
        let mut bad = Vec::new();
        loop {
            bad.clear();
            for (name, x, y) in &pts {
                let (c, t) = (pixel(*x, *y), self.truth(*x, *y));
                if !near(c, t, 16) {
                    bad.push(format!("{name}: {:?} {c:06x}, behind is {:?}", class(c), class(t)));
                }
            }
            if bad.is_empty() || t0.elapsed().as_secs_f64() > 1.5 {
                break;
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        self.edges += 1;
        let c = client(self.our);
        save_rect(c.left - 24, c.bottom - 40, 64, 64, &format!("edge-{:02}", self.edges));
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        if bad.is_empty() {
            log(&format!(
                "border band {what}: ok, {} points the colour behind (in {ms:.0} ms){}",
                pts.len(),
                if self.live { " (window left out of captures: the band reads through it)" } else { "" }
            ));
        } else {
            self.edge_bad += 1;
            log(&format!("border band {what}: STRIP, {} of {} points wrong after 1.5 s: {}", bad.len(), pts.len(), bad.iter().take(4).cloned().collect::<Vec<_>>().join("; ")));
        }
    }
}

/// Every channel within `tol`.
fn near(a: u32, b: u32, tol: i32) -> bool {
    (0..3).all(|i| ((a >> (8 * i) & 0xff) as i32 - (b >> (8 * i) & 0xff) as i32).abs() <= tol)
}

fn set_a(col: u32) {
    A_COL.store(col, Ordering::Relaxed);
    A_SPLIT.store(-1, Ordering::Relaxed);
    repaint(SHEET_A.load(Ordering::Relaxed));
}

fn place_under(h: isize, our: HWND, show: bool) {
    unsafe {
        let _ = SetWindowPos(HWND(h as _), Some(our), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | if show { SWP_SHOWWINDOW } else { SET_WINDOW_POS_FLAGS(0) });
    }
}

fn sampler(our: isize) {
    let our = HWND(our as _);
    let live = crate::backdrop::mode() == 5;
    let mini = util::flag("--mini");
    let mut run = Run { our, live, mini, checks: 0, stale: 0, worst: 0.0, edges: 0, edge_bad: 0, b_on: false, fs_checks: 0, fs_stale: 0, fs_worst: 0.0, flicker: 0 };
    let pause = |ms: u64| std::thread::sleep(Duration::from_millis(ms));
    if live && !mini {
        let r = client(our);
        let (x, y) = run.g();
        crate::backdrop::set_probe(x - r.left, y - r.top);
    }
    let (a, b) = (SHEET_A.load(Ordering::Relaxed), SHEET_B.load(Ordering::Relaxed));
    unsafe {
        // a move first (what the user saw as right)
        let mut wr = RECT::default();
        let _ = GetWindowRect(our, &mut wr);
        let _ = SetWindowPos(our, None, wr.left + 1, wr.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        let _ = SetWindowPos(our, None, wr.left, wr.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
    run.expect("after a move", GREEN, Instant::now());
    run.edges("after a move");
    pause(300);
    if util::arg("--quick").is_some() {
        // (corner variants: a few changes, the band after each, then minimize / restore)
        for (n, col) in [(1, MAGENTA), (2, GREEN)] {
            set_a(col);
            run.expect(&format!("the window behind changed colour ({n})"), col, Instant::now());
            run.edges(&format!("after colour change {n}"));
        }
        place_under(b, our, true);
        run.b_on = true;
        run.expect("a window opened behind", RED, Instant::now());
        run.edges("after a window opened behind");
        unsafe {
            let _ = ShowWindow(HWND(b as _), SW_HIDE);
        }
        run.b_on = false;
        run.expect("the window behind closed", GREEN, Instant::now());
        unsafe {
            let _ = ShowWindowAsync(our, SW_MINIMIZE);
        }
        pause(700);
        unsafe {
            let _ = ShowWindowAsync(our, SW_RESTORE);
        }
        pause(30);
        unsafe {
            let _ = SetWindowPos(HWND(a as _), Some(our), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        pause(600);
        run.edges("after the restore");
        set_a(MAGENTA);
        run.expect("the window behind changed after the restore", MAGENTA, Instant::now());
        log(&format!("quick (corner way {}): {} of {} changes followed live, {} STALE; border band {} of {} ok", util::arg("--corner-way").unwrap_or_else(|| "0".into()), run.checks - run.stale, run.checks, run.stale, run.edges - run.edge_bad, run.edges));
        log(&format!("behind real: {}", if run.stale == 0 && run.edge_bad == 0 { "ok" } else { "FAILED" }));
        DONE.store(true, Ordering::Relaxed);
        return;
    }
    for (n, col) in [(1, MAGENTA), (2, GREEN), (3, MAGENTA), (4, GREEN)] {
        set_a(col);
        run.expect(&format!("the window behind changed colour ({n})"), col, Instant::now());
        run.edges(&format!("after colour change {n}"));
        pause(250);
    }
    // another window opens behind the viewer, comes forward, goes back, closes
    place_under(b, our, true);
    run.b_on = true;
    run.expect("a window opened behind", RED, Instant::now());
    run.edges("after a window opened behind");
    pause(250);
    place_under(a, our, false);
    run.b_on = false;
    run.expect("switched to the other window behind", GREEN, Instant::now());
    run.edges("after switching to the other window");
    pause(250);
    place_under(b, our, false);
    run.b_on = true;
    run.expect("switched back", RED, Instant::now());
    run.edges("after switching back");
    pause(250);
    unsafe {
        let _ = ShowWindow(HWND(b as _), SW_HIDE);
    }
    run.b_on = false;
    run.expect("the window behind closed", GREEN, Instant::now());
    run.edges("after the window behind closed");
    pause(250);
    // a page behind scrolls: a colour edge moves down past the glass
    let ar = client(HWND(a as _));
    let gy = run.g().1 - ar.top;
    A_TOP.store(MAGENTA, Ordering::Relaxed);
    let mut y = gy - 300;
    while y <= gy + 300 {
        A_SPLIT.store(y.max(0), Ordering::Relaxed);
        repaint(a);
        pause(16);
        y += 30;
    }
    run.expect("a page behind scrolled", MAGENTA, Instant::now());
    pause(250);
    set_a(GREEN);
    run.expect("the page behind scrolled back", GREEN, Instant::now());
    run.edges("after the scroll");
    // the focus leaves FastViewer and comes back
    front(HWND(SHEET_C.load(Ordering::Relaxed) as _));
    pause(300);
    run.edges("after FastViewer lost the focus");
    front(our);
    pause(300);
    run.edges("after FastViewer got the focus back");
    pause(250);
    // minimize, change what is behind, restore
    unsafe {
        let _ = ShowWindowAsync(our, SW_MINIMIZE);
    }
    pause(700);
    set_a(MAGENTA);
    pause(300);
    unsafe {
        let _ = ShowWindowAsync(our, SW_RESTORE);
    }
    let t0 = Instant::now();
    pause(30);
    unsafe {
        // (the restore puts the viewer on top; the sheet back right under it)
        let _ = SetWindowPos(HWND(a as _), Some(our), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    run.expect("restored (the window behind changed while it was minimized)", MAGENTA, t0);
    pause(300);
    run.edges("0.3 s after the restore");
    pause(900);
    run.edges("1.2 s after the restore");
    set_a(GREEN);
    run.expect("the window behind changed after the restore", GREEN, Instant::now());
    pause(300);
    run.edges("at the end");
    full_screen_phase(&mut run);
    flicker_check(&mut run);
    log(&format!(
        "way {}: {} of {} changes followed live (worst {:.0} ms), {} STALE; border band {} of {} ok",
        crate::backdrop::mode(),
        run.checks - run.stale,
        run.checks,
        run.worst,
        run.stale,
        run.edges - run.edge_bad,
        run.edges
    ));
    log(&format!(
        "full-screen page behind (nudge {}): {} of {} changes followed live (worst {:.0} ms), {} STALE; flicker: {} odd samples",
        crate::window::glass_poke_kind(),
        run.fs_checks - run.fs_stale,
        run.fs_checks,
        run.fs_worst,
        run.fs_stale,
        run.flicker
    ));
    log(&format!("behind real: {}", if run.stale == 0 && run.edge_bad == 0 && run.fs_stale == 0 && run.flicker == 0 { "ok" } else { "FAILED" }));
    DONE.store(true, Ordering::Relaxed);
}

/// Brings the viewer to the front (the visible batch only).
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

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let h = HWND(v.t_hwnd() as _);
    match step {
        1 => {
            let look = util::arg("--looks").unwrap_or_else(|| "Glass".into());
            v.t_set_look(c, &look);
            front(h);
            if v.t_player().map(|p| !p.playing()).unwrap_or(false) {
                v.t_toggle_play(c);
            }
            log(&format!("look {look}, way {} (backdrop.rs)", crate::backdrop::mode()));
            Some(1.0)
        }
        2 => {
            let (our, r) = (h.0 as isize, client(h));
            std::thread::spawn(move || sheets_thread(our, r));
            Some(1.0)
        }
        3 => {
            if !STARTED.load(Ordering::Relaxed) {
                return Some(0.2);
            }
            let our = h.0 as isize;
            std::thread::spawn(move || sampler(our));
            Some(1.0)
        }
        _ if DONE.load(Ordering::Relaxed) || step > 900 => {
            if step > 900 {
                log("gave up (the checks took over 100 s)");
            }
            unsafe {
                let _ = PostMessageW(Some(HWND(SHEET_B.load(Ordering::Relaxed) as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
                let _ = PostMessageW(Some(HWND(SHEET_C.load(Ordering::Relaxed) as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
                D_QUIT.store(true, Ordering::Relaxed);
                let _ = PostMessageW(Some(HWND(SHEET_A.load(Ordering::Relaxed) as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            util::log("test behindreal end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
        _ => Some(0.25),
    }
}

// ------------------------------------------------------------------------------------------------ glassreal
// `--test glassreal` (5 Dec 2026 report: in a Custom look the glass slider did nothing): VISIBLE (the compositor's
// live glass over a playing video only exists on the real screen). The look as given (run3's -Look), a video
// playing, the bars shown: the bottom bar is read from the SCREEN at Glass 0 and 100, with Settings closed and while
// the slider is dragged (the preview). At 100 the picture under the bar must be clearly blurred (less detail).

/// The screen pixels of a rectangle (BGRA rows).
pub(crate) fn screen_px(x: i32, y: i32, w: i32, h: i32) -> Vec<u8> {
    unsafe {
        let sdc = GetDC(None);
        let mdc = CreateCompatibleDC(Some(sdc));
        let bmp = CreateCompatibleBitmap(sdc, w, h);
        let old = SelectObject(mdc, bmp.into());
        let _ = BitBlt(mdc, 0, 0, w, h, Some(sdc), x, y, SRCCOPY);
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -h, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
        let mut px = vec![0u8; (w * h * 4) as usize];
        GetDIBits(mdc, bmp, 0, h as u32, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
        SelectObject(mdc, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mdc);
        ReleaseDC(None, sdc);
        px
    }
}

/// The window's area of the screen as a BMP in --out (only the test window's own area).
fn save_window(h: HWND, name: &str) {
    let r = client(h);
    save_rect(r.left, r.top, r.right - r.left, r.bottom - r.top, name);
}

/// A rectangle of the screen as a BMP in --out.
pub(crate) fn save_rect(x: i32, y: i32, w: i32, ht: i32, name: &str) {
    let Some(out) = util::arg("--out") else { return };
    let px = screen_px(x, y, w, ht);
    let mut f = Vec::with_capacity(54 + px.len());
    f.extend_from_slice(b"BM");
    f.extend_from_slice(&(54 + px.len() as u32).to_le_bytes());
    f.extend_from_slice(&0u32.to_le_bytes());
    f.extend_from_slice(&54u32.to_le_bytes());
    f.extend_from_slice(&40u32.to_le_bytes());
    f.extend_from_slice(&w.to_le_bytes());
    f.extend_from_slice(&(-ht).to_le_bytes());
    f.extend_from_slice(&1u16.to_le_bytes());
    f.extend_from_slice(&32u16.to_le_bytes());
    f.extend_from_slice(&[0u8; 24]);
    f.extend_from_slice(&px);
    let _ = std::fs::write(std::path::Path::new(&out).join(format!("{name}.bmp")), f);
}

/// Detail under the bottom bar, read from the screen: the mean squared step between neighbours in a band between
/// its time bar and its buttons (its middle, over the picture).
fn bar_detail(h: HWND, c: &Ctx) -> f32 {
    let Some(p) = crate::vtest_4b::pill(c) else { return -1.0 };
    let s = c.ui.scale;
    let r = client(h);
    // (the middle of the bar: over the picture even for a tall video, whose sides are the blurred fill)
    let (x, y) = (r.left + ((p.x + p.w * 0.38) * s) as i32, r.top + ((p.y + p.h * 0.36) * s) as i32);
    let (w, ht) = (((p.w * 0.24) * s) as i32, ((p.h * 0.08) * s).max(2.0) as i32);
    let px = screen_px(x, y, w, ht);
    let (mut sum, mut n) = (0f32, 0f32);
    for yy in 0..ht as usize {
        for xx in 1..w as usize {
            let i = (yy * w as usize + xx) * 4;
            sum += (0..3).map(|k| (px[i + k] as f32 - px[i - 4 + k] as f32).powi(2)).sum::<f32>();
            n += 1.0;
        }
    }
    sum / n.max(1.0)
}

static GR: std::sync::Mutex<Vec<f32>> = std::sync::Mutex::new(Vec::new());
static GR_BAD: AtomicU32 = AtomicU32::new(0);

pub fn glassreal(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let h = HWND(v.t_hwnd() as _);
    let glog = |s: &str| util::log(&format!("test glassreal: {s}"));
    let judge = |what: &str, d0: f32, d1: f32| {
        let ok = d0 > 0.0 && d1 >= 0.0 && d1 < d0 * 0.7;
        if !ok {
            GR_BAD.fetch_add(1, Ordering::Relaxed);
        }
        util::log(&format!("test glassreal: {what}: detail under the bar {d0:.1} at 0 -> {d1:.1} at 100: {}", if ok { "ok (blurred)" } else { "FAILED (not clearly blurred)" }));
    };
    let set_glass = |v: &mut Viewer, c: &mut Ctx, g: f32| {
        // as Settings' slider does (live): the frost, every glass redrawn
        c.ui.theme.frost = g;
        v.t_glass_value(c, g);
    };
    match step {
        1 => {
            front(h);
            if v.t_player().map(|p| !p.playing()).unwrap_or(false) {
                v.t_toggle_play(c);
            }
            glog(&format!("look {}, live glass {}", c.ui.theme.look.id(), crate::gfx::LIVE_GLASS.load(Ordering::Relaxed)));
            Some(1.0)
        }
        2 => {
            v.t_bars(&mut c.ui, true);
            set_glass(v, c, 0.0);
            Some(0.8)
        }
        3 => {
            let d = bar_detail(h, c);
            GR.lock().unwrap().push(d);
            save_window(h, "glassreal_1_bars_0");
            set_glass(v, c, 1.0);
            Some(0.8)
        }
        4 => {
            let d = bar_detail(h, c);
            save_window(h, "glassreal_2_bars_100");
            let d0 = GR.lock().unwrap()[0];
            judge("Settings closed (the bars over the playing video)", d0, d);
            set_glass(v, c, 0.0);
            v.t_act(c, "settings");
            Some(0.7)
        }
        5 => {
            let pages = v.t_settings_pages();
            if let Some(i) = pages.iter().position(|p| *p == "Appearance") {
                v.t_settings_page(c, i);
            }
            Some(0.6)
        }
        6 => {
            v.t_glass_drag(c, 0.0, false);
            Some(0.8)
        }
        7 => {
            let d = bar_detail(h, c);
            GR.lock().unwrap().push(d);
            save_window(h, "glassreal_3_drag_0");
            v.t_glass_drag(c, 100.0, false);
            Some(0.8)
        }
        8 => {
            let d = bar_detail(h, c);
            save_window(h, "glassreal_4_drag_100");
            let d0 = GR.lock().unwrap()[1];
            judge("while the slider is dragged (Settings stepped back)", d0, d);
            v.t_glass_drag(c, 100.0, true);
            Some(0.8)
        }
        9 => {
            save_window(h, "glassreal_5_let_go");
            v.t_close_settings(c);
            Some(0.4)
        }
        _ => {
            let bad = GR_BAD.load(Ordering::Relaxed);
            glog(&format!("glass real: {}", if bad == 0 { "ok".to_string() } else { format!("{bad} FAILED") }));
            util::log("test glassreal end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}

// ------------------------------------------------------------------------------------- a full-screen page behind
// The user, 5 Dec 2026 (point 1): whitescreen.im behind FastViewer (kept on top): a click and the page goes full screen
// white; the acrylic glass often kept the old page until the cursor hid itself or a menu opened. Sheet D does what a
// browser does: a window drawn by the graphics card (a flip-model swap chain), brought forward, then full screen (the
// whole monitor) in another colour, then other colours while full screen (no window change at all), then back. The
// viewer is kept on top meanwhile. 5 times; each change must reach the glass within 1.5 s.

fn d_order(state: u32, col: u32) {
    D_COL.store(col, Ordering::Relaxed);
    D_STATE.store(state, Ordering::Relaxed);
    let g = D_GEN.fetch_add(1, Ordering::Relaxed) + 1;
    let t0 = Instant::now();
    while D_DONE_GEN.load(Ordering::Relaxed) < g && t0.elapsed().as_secs_f64() < 2.0 {
        std::thread::sleep(Duration::from_millis(1));
    }
}

extern "system" fn d_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

fn d_thread(our: isize) {
    use windows::Win32::Graphics::Direct3D::*;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::Common::*;
    use windows::Win32::Graphics::Dxgi::*;
    unsafe {
        let inst = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW { lpfnWndProc: Some(d_proc), hInstance: inst.into(), lpszClassName: w!("FV2BehindD3D"), hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(), ..Default::default() };
        RegisterClassW(&wc);
        let d = CreateWindowExW(WINDOW_EX_STYLE(0), w!("FV2BehindD3D"), w!("FastViewer test page"), WS_POPUP, 0, 0, 100, 100, None, None, Some(inst.into()), None).unwrap_or_default();
        SHEET_D.store(d.0 as isize, Ordering::Relaxed);
        let mut dev = None;
        let mut ctx = None;
        if D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx)).is_err() {
            log("full-screen page: no D3D device");
            return;
        }
        let (dev, ctx): (ID3D11Device, ID3D11DeviceContext) = (dev.unwrap(), ctx.unwrap());
        let Ok(factory) = CreateDXGIFactory2::<IDXGIFactory2>(DXGI_CREATE_FACTORY_FLAGS(0)) else { return };
        let desc = DXGI_SWAP_CHAIN_DESC1 {
            Width: 0,
            Height: 0,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            Scaling: DXGI_SCALING_STRETCH,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            ..Default::default()
        };
        let Ok(swap) = factory.CreateSwapChainForHwnd(&dev, d, &desc, None, None) else {
            log("full-screen page: no swap chain");
            return;
        };
        let draw = |col: u32| {
            if let Ok(tex) = swap.GetBuffer::<ID3D11Texture2D>(0) {
                let mut rtv = None;
                if dev.CreateRenderTargetView(&tex, None, Some(&mut rtv)).is_ok() {
                    let f = |i: u32| (col >> (8 * i) & 0xff) as f32 / 255.0;
                    // (colours are 0x00BBGGRR; the buffer is BGRA, ClearRenderTargetView takes RGBA)
                    ctx.ClearRenderTargetView(rtv.as_ref().unwrap(), &[f(0), f(1), f(2), 1.0]);
                }
            }
            let _ = swap.Present(1, DXGI_PRESENT(0));
        };
        let mut done = 0u32;
        let mut size = (0, 0);
        while !D_QUIT.load(Ordering::Relaxed) {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
            let g = D_GEN.load(Ordering::Relaxed);
            if g != done {
                done = g;
                let st = D_STATE.load(Ordering::Relaxed);
                if st == 0 {
                    let _ = ShowWindow(d, SW_HIDE);
                } else {
                    let r = if st == 2 {
                        let m = MonitorFromWindow(HWND(our as _), MONITOR_DEFAULTTONEAREST);
                        let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
                        let _ = GetMonitorInfoW(m, &mut mi);
                        mi.rcMonitor
                    } else {
                        let c = client(HWND(our as _));
                        RECT { left: c.left - 200, top: c.top - 120, right: c.right + 200, bottom: c.bottom + 120 }
                    };
                    let (w, h) = (r.right - r.left, r.bottom - r.top);
                    // brought forward right under the viewer (above sheets A and B), as a click on the page does
                    let _ = SetWindowPos(d, Some(HWND(our as _)), r.left, r.top, w, h, SWP_SHOWWINDOW | SWP_NOACTIVATE);
                    if size != (w, h) {
                        size = (w, h);
                        let _ = swap.ResizeBuffers(0, w as u32, h as u32, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0));
                    }
                    draw(D_COL.load(Ordering::Relaxed));
                    // (a browser keeps presenting for a moment after a change)
                    draw(D_COL.load(Ordering::Relaxed));
                }
                D_DONE_GEN.store(g, Ordering::Relaxed);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        let _ = DestroyWindow(d);
    }
}

fn full_screen_phase(run: &mut Run) {
    let our = run.our;
    unsafe {
        // FastViewer kept on top, as the user had it
        let _ = SetWindowPos(our, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    let o = our.0 as isize;
    std::thread::spawn(move || d_thread(o));
    let t0 = Instant::now();
    while SHEET_D.load(Ordering::Relaxed) == 0 && t0.elapsed().as_secs_f64() < 3.0 {
        std::thread::sleep(Duration::from_millis(5));
    }
    let mut count = |run: &mut Run, r: Option<f64>| {
        run.fs_checks += 1;
        match r {
            Some(ms) => run.fs_worst = run.fs_worst.max(ms),
            None => run.fs_stale += 1,
        }
    };
    for n in 1..=5 {
        d_order(1, MAGENTA);
        let r = run.expect(&format!("page {n}: the page came forward behind"), MAGENTA, Instant::now());
        count(run, r);
        std::thread::sleep(Duration::from_millis(300));
        let t = Instant::now();
        d_order(2, WHITE);
        let r = run.expect(&format!("page {n}: the page went full screen white"), WHITE, t);
        count(run, r);
        run.edges(&format!("page {n}: full screen"));
        std::thread::sleep(Duration::from_millis(300));
        let t = Instant::now();
        d_order(2, RED);
        let r = run.expect(&format!("page {n}: the full-screen page turned red (no window change)"), RED, t);
        count(run, r);
        std::thread::sleep(Duration::from_millis(300));
        let t = Instant::now();
        d_order(2, WHITE);
        let r = run.expect(&format!("page {n}: and white again"), WHITE, t);
        count(run, r);
        std::thread::sleep(Duration::from_millis(300));
        let t = Instant::now();
        d_order(1, MAGENTA);
        let r = run.expect(&format!("page {n}: the page left full screen"), MAGENTA, t);
        count(run, r);
        std::thread::sleep(Duration::from_millis(300));
    }
    d_order(0, 0);
    unsafe {
        let _ = SetWindowPos(our, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        // (sheet A back right under the viewer)
        let _ = SetWindowPos(HWND(SHEET_A.load(Ordering::Relaxed) as _), Some(our), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    set_a(GREEN);
    run.expect("after the page phase", GREEN, Instant::now());
}

/// Does a nudge show (a blink of the glass)? Nothing changes behind; 10 nudges 100 ms apart while the glass is read
/// every ~2 ms; a sample more than 30 off the glass's usual colour in a channel is an odd one.
fn flicker_check(run: &mut Run) {
    std::thread::sleep(Duration::from_millis(400));
    let base = run.read_g();
    let our = run.our;
    let t0 = Instant::now();
    let mut next = 0.0;
    let (mut odd, mut n, mut worst) = (0u32, 0u32, 0u32);
    while t0.elapsed().as_secs_f64() < 1.2 {
        let t = t0.elapsed().as_secs_f64();
        if t >= next && next < 1.0 {
            unsafe {
                let _ = PostMessageW(Some(our), crate::window::WM_APP_GLASSPOKE, WPARAM(0), LPARAM(0));
            }
            next += 0.1;
        }
        let c = run.read_g();
        n += 1;
        if !near(c, base, 30) {
            odd += 1;
            worst = c;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    run.flicker = odd;
    log(&format!(
        "flicker (nudge {}): {odd} of {n} samples off the glass's colour {base:06x}{}",
        crate::window::glass_poke_kind(),
        if odd > 0 { format!(" (e.g. {worst:06x})") } else { String::new() }
    ));
}

// ------------------------------------------------------------------------------- moving and resizing for real
// `--test movesize` (VISIBLE, 5 Dec 2026, the user's points 3 and 4): the real mouse (SendInput) on the real window.
// 3: the right edge pressed just inside the visible edge and dragged 12 x 10 px out and back; for each step the time
//    until the screen shows the window's edge there (the window's glass, not the green sheet behind it) is measured;
//    the glass's colour before, while and after (Windows' blur while resizing, acrylic after) is compared.
// 4: Settings open; its top (above the header, and a gap of the header) dragged 60 x 40 px: the window must move.

static MS_POINTS: std::sync::Mutex<Vec<(i32, i32)>> = std::sync::Mutex::new(Vec::new());

pub(crate) fn mouse(x: i32, y: i32, flags: windows::Win32::UI::Input::KeyboardAndMouse::MOUSE_EVENT_FLAGS) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    unsafe {
        let (vx, vy) = (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN));
        let (vw, vh) = (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN));
        let dx = ((x - vx) as i64 * 65535 / (vw - 1).max(1) as i64) as i32;
        let dy = ((y - vy) as i64 * 65535 / (vh - 1).max(1) as i64) as i32;
        let i = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx, dy, mouseData: 0, dwFlags: flags | MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK, time: 0, dwExtraInfo: 0 } } };
        SendInput(&[i], std::mem::size_of::<INPUT>() as i32);
    }
}

fn win_rect(h: HWND) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut r);
    }
    r
}

/// The x of the window's right edge on the screen along row `y` (the first pixel from `from` on that is the sheet).
fn screen_edge(from: i32, y: i32, sheet: u32) -> i32 {
    let px = screen_px(from, y, 480, 1);
    for i in 0..480usize {
        let c = px[i * 4] as u32 | (px[i * 4 + 1] as u32) << 8 | (px[i * 4 + 2] as u32) << 16;
        // (BGRA -> 0x00RRGGBB; the sheet colours are 0x00BBGGRR)
        let c = (c >> 16 & 0xff) | (c & 0xff00) | (c & 0xff) << 16;
        if near(c, sheet, 40) {
            return from + i as i32;
        }
    }
    from + 480
}

fn resize_part(our: HWND) -> (u32, f64, f64, i32) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    front(our);
    std::thread::sleep(Duration::from_millis(300));
    let r0 = win_rect(our);
    let y = (r0.top + r0.bottom) / 2;
    let gx = r0.left + 40;
    let gy = r0.top + (r0.bottom - r0.top) * 35 / 100;
    let sheet = A_COL.load(Ordering::Relaxed);
    // the press just inside the visible right edge (the same zone as before 5 Dec)
    let x0 = r0.right - 3;
    mouse(x0, y, MOUSE_EVENT_FLAGS(0));
    // (the bars come up with the mouse and go again: the glass is read once they are gone)
    std::thread::sleep(Duration::from_millis(3500));
    let before = pixel(gx, gy);
    if near(before, sheet, 6) {
        log("resize: the glass point shows the sheet itself (the window is not there?)");
    }
    let (n0, us0) = (crate::window::RESIZE_N.load(Ordering::Relaxed), crate::window::RESIZE_US.load(Ordering::Relaxed));
    crate::window::RESIZE_MAX_US.store(0, Ordering::Relaxed);
    mouse(x0, y, MOUSEEVENTF_LEFTDOWN);
    std::thread::sleep(Duration::from_millis(120));
    // the screen's edge read on its own thread meanwhile
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let st = stop.clone();
    let t0 = Instant::now();
    let reader = std::thread::spawn(move || {
        let mut v = Vec::new();
        while !st.load(Ordering::Relaxed) {
            v.push((t0.elapsed().as_secs_f64() * 1000.0, screen_edge(r0.right - 30, gy, sheet)));
        }
        v
    });
    // the mouse as a real one moves it: 1 px a millisecond, 200 px out, a rest, 200 px back, a rest
    let mut path = Vec::new();
    let go = |path: &mut Vec<(f64, i32)>, from: i32, to: i32| {
        let dir = if to > from { 1 } else { -1 };
        let mut x = from;
        while x != to {
            x += dir;
            mouse(x0 + x, y, MOUSE_EVENT_FLAGS(0));
            path.push((t0.elapsed().as_secs_f64() * 1000.0, r0.right + x));
            let t = Instant::now();
            while t.elapsed().as_secs_f64() < 0.001 {
                std::hint::spin_loop();
            }
        }
    };
    let dist: i32 = util::arg("--resize-px").and_then(|v| v.parse().ok()).unwrap_or(200);
    go(&mut path, 0, dist);
    let out_end = t0.elapsed().as_secs_f64() * 1000.0;
    std::thread::sleep(Duration::from_millis(1200));
    let during = pixel(gx, gy);
    go(&mut path, dist, 0);
    let back_end = t0.elapsed().as_secs_f64() * 1000.0;
    std::thread::sleep(Duration::from_millis(1200));
    stop.store(true, Ordering::Relaxed);
    let seen = reader.join().unwrap_or_default();
    let moved = dist;
    mouse(x0, y, MOUSEEVENTF_LEFTUP);
    // the glass right after letting go, and later
    let mut after = Vec::new();
    let t = Instant::now();
    for at in [30.0, 100.0, 200.0, 400.0, 800.0] {
        while t.elapsed().as_secs_f64() * 1000.0 < at {
            std::thread::sleep(Duration::from_millis(2));
        }
        after.push(pixel(gx, gy));
    }
    // how late the screen's edge was: for each reading, the time since the mouse was at that place
    // (5 Dec: batches 3 - 5 also counted the readings of the rest after each sweep, when the edge had long arrived, as
    // lag growing up to the 1.2 s rest: now only readings until the edge reaches where the mouse stopped, each against
    // the first time the mouse was at that place in that sweep)
    let catch = |end: f64, target: i32| seen.iter().find(|(t, e)| *t >= end && (*e - target).abs() <= 3).map(|(t, _)| t - end).unwrap_or(-1.0);
    let (c_out, c_back) = (catch(out_end, r0.right + dist), catch(back_end, r0.right));
    let mut lags = Vec::new();
    let sweeps = [(0.0, out_end + c_out.max(0.0), &path[..dist as usize]), (out_end + 1100.0, back_end + c_back.max(0.0), &path[dist as usize..])];
    for &(t, e) in &seen {
        for &(a, b, sw) in &sweeps {
            if t >= a && t <= b {
                if let Some(&(tm, _)) = sw.iter().filter(|(tm, _)| *tm <= t).find(|(_, x)| (*x - e).abs() <= 2) {
                    lags.push(t - tm);
                }
            }
        }
    }
    lags.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let med = lags.get(lags.len() / 2).copied().unwrap_or(-1.0);
    let worst = lags.last().copied().unwrap_or(-1.0);
    let (n1, us1) = (crate::window::RESIZE_N.load(Ordering::Relaxed), crate::window::RESIZE_US.load(Ordering::Relaxed));
    let steps = n1.saturating_sub(n0);
    log(&format!(
        "resize: {steps} size steps drawn; each waited {:.1} ms for its picture on average, {:.1} ms at most",
        if steps > 0 { (us1 - us0) as f64 / steps as f64 / 1000.0 } else { 0.0 },
        crate::window::RESIZE_MAX_US.load(Ordering::Relaxed) as f64 / 1000.0
    ));
    let off = |c: u32| (0..3).map(|i| ((c >> (8 * i) & 0xff) as i32 - (before >> (8 * i) & 0xff) as i32).abs()).max().unwrap_or(0);
    let after_worst = after.iter().map(|&c| off(c)).max().unwrap_or(0);
    log(&format!(
        "resize at a real mouse's rate (1 px / ms, {} edge readings): the screen's edge was {med:.0} ms behind the mouse (median), {worst:.0} ms (worst); after the mouse stopped it caught up in {c_out:.0} ms (out) and {c_back:.0} ms (back)",
        seen.len()
    ));
    log(&format!(
        "resize: the glass before {before:06x}, while resizing {during:06x} ({} off), after letting go {} ({after_worst} off at most)",
        off(during),
        after.iter().map(|c| format!("{c:06x}")).collect::<Vec<_>>().join(" ")
    ));
    (((c_out > 150.0 || c_back > 150.0 || c_out < 0.0) as u32), med, worst, after_worst)
}

fn move_part(our: HWND, x: i32, y: i32, what: &str) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let r0 = win_rect(our);
    mouse(x, y, MOUSE_EVENT_FLAGS(0));
    std::thread::sleep(Duration::from_millis(150));
    mouse(x, y, MOUSEEVENTF_LEFTDOWN);
    std::thread::sleep(Duration::from_millis(100));
    for i in 1..=10 {
        mouse(x + i * 6, y + i * 4, MOUSE_EVENT_FLAGS(0));
        std::thread::sleep(Duration::from_millis(20));
    }
    std::thread::sleep(Duration::from_millis(100));
    mouse(x + 60, y + 40, MOUSEEVENTF_LEFTUP);
    std::thread::sleep(Duration::from_millis(250));
    let r1 = win_rect(our);
    let (dx, dy) = (r1.left - r0.left, r1.top - r0.top);
    let ok = (dx - 60).abs() <= 3 && (dy - 40).abs() <= 3;
    log(&format!("settings open, dragging {what}: the window moved {dx}, {dy} px: {}", if ok { "ok" } else { "FAILED" }));
    // back where it was
    unsafe {
        let _ = SetWindowPos(our, None, r0.left, r0.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
    ok
}

fn movesize_thread(our: isize) {
    let our = HWND(our as _);
    std::thread::sleep(Duration::from_millis(500));
    let (bad, _, _, _) = resize_part(our);

    std::thread::sleep(Duration::from_millis(500));
    // (let the script open Settings and find the points)
    MS_STEP.store(1, Ordering::Relaxed);
    let t0 = Instant::now();
    while MS_STEP.load(Ordering::Relaxed) != 2 && t0.elapsed().as_secs_f64() < 5.0 {
        std::thread::sleep(Duration::from_millis(20));
    }
    let pts = MS_POINTS.lock().unwrap().clone();
    let mut fails = bad;
    if pts.is_empty() {
        log("settings open: no point of its top drags the window (hit test): FAILED");
        fails += 1;
    }
    for (i, (x, y)) in pts.iter().enumerate() {
        if !move_part(our, *x, *y, if i == 0 { "the top above the header" } else { "a gap of the header" }) {
            fails += 1;
        }
    }
    log(&format!("move size: {}", if fails == 0 { "ok" } else { "FAILED" }));
    DONE.store(true, Ordering::Relaxed);
}

static MS_STEP: AtomicU32 = AtomicU32::new(0);

pub fn movesize(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let h = HWND(v.t_hwnd() as _);
    match step {
        1 => {
            let look = util::arg("--looks").unwrap_or_else(|| "Glass".into());
            v.t_set_look(c, &look);
            front(h);
            if v.t_player().map(|p| !p.playing()).unwrap_or(false) {
                v.t_toggle_play(c);
            }
            log(&format!("movesize: look {look}, resize fix {}", util::arg("--resize-fix").unwrap_or_else(|| "on".into())));
            Some(1.0)
        }
        2 => {
            let (our, r) = (h.0 as isize, client(h));
            std::thread::spawn(move || sheets_thread(our, r));
            Some(1.0)
        }
        3 => {
            if !STARTED.load(Ordering::Relaxed) {
                return Some(0.2);
            }
            let our = h.0 as isize;
            std::thread::spawn(move || movesize_thread(our));
            Some(0.5)
        }
        _ if DONE.load(Ordering::Relaxed) || step > 400 => {
            unsafe {
                let _ = PostMessageW(Some(HWND(SHEET_B.load(Ordering::Relaxed) as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
                let _ = PostMessageW(Some(HWND(SHEET_C.load(Ordering::Relaxed) as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
                let _ = PostMessageW(Some(HWND(SHEET_A.load(Ordering::Relaxed) as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
            v.t_close_settings(c);
            util::log("test movesize end");
            c.acts.push(Act::Close);
            None
        }
        _ => {
            if MS_STEP.load(Ordering::Relaxed) == 1 {
                MS_STEP.store(3, Ordering::Relaxed);
                v.t_act(c, "settings");
                return Some(0.8);
            }
            if MS_STEP.load(Ordering::Relaxed) == 3 {
                // the points of Settings' top that drag the window (the UI's own hit test), in screen pixels
                let s = c.ui.scale;
                let r = client(h);
                let mut pts = Vec::new();
                let cands = [(c.ui.w * 0.5, 20.0), (c.ui.w * 0.5, 40.0)];
                for (x, y) in cands {
                    if c.ui.hit_kind(x, y) == crate::ui::HitKind::Caption {
                        pts.push((r.left + (x * s) as i32, r.top + (y * s) as i32));
                        break;
                    }
                }
                // a gap of the header: scan its row (the title's row) for a caption point between the title and the search
                let ty = (c.ui.menu_top + 10.0).max(60.0) + 17.0;
                let mut x = c.ui.w * 0.2;
                while x < c.ui.w * 0.8 {
                    if c.ui.hit_kind(x, ty) == crate::ui::HitKind::Caption {
                        pts.push((r.left + (x * s) as i32, r.top + (ty * s) as i32));
                        break;
                    }
                    x += 8.0;
                }
                log(&format!("settings open: {} points of its top drag the window (hit test)", pts.len()));
                *MS_POINTS.lock().unwrap() = pts;
                MS_STEP.store(2, Ordering::Relaxed);
            }
            Some(0.25)
        }
    }
}

// ----------------------------------------------------------------------------------- the frame (hidden test)
// `--test framecheck` (hidden, 5 Dec 2026, the user's point 2): no frame (the window rectangle is the visible window),
// the window's own edges resize it in the same zone inside the visible edge as before, the middle doesn't; Settings'
// top and header gaps drag the window, its Done button doesn't.
pub fn framecheck(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let h = HWND(v.t_hwnd() as _);
    let mut bad = 0;
    let mut chk = |what: &str, ok: bool, d: String| {
        if !ok {
            bad += 1;
        }
        util::log(&format!("test framecheck: {what}: {} {d}", if ok { "ok" } else { "FAILED" }));
    };
    match step {
        1 => {
            let wr = win_rect(h);
            let cr = client(h);
            chk("the window rectangle is the visible window (no frame)", wr == cr, format!("(window {wr:?}, visible {cr:?})"));
            let (bw, bh) = crate::window::border_size(h);
            chk("border size 0", bw == 0 && bh == 0, format!("({bw}, {bh})"));
            let hit = |x: i32, y: i32| unsafe { SendMessageW(h, WM_NCHITTEST, None, Some(LPARAM(((y as u32 & 0xffff) << 16 | (x as u32 & 0xffff)) as isize))).0 as u32 };
            let ym = (wr.top + wr.bottom) / 2;
            let xm = (wr.left + wr.right) / 2;
            chk("1 px inside the left edge resizes", hit(wr.left + 1, ym) == HTLEFT, String::new());
            chk("4 px inside the left edge resizes", hit(wr.left + 4, ym) == HTLEFT, String::new());
            chk("4 px inside the right edge resizes", hit(wr.right - 5, ym) == HTRIGHT, String::new());
            chk("4 px inside the bottom edge resizes", hit(xm, wr.bottom - 5) == HTBOTTOM, String::new());
            chk("the bottom-left corner resizes both ways", hit(wr.left + 2, wr.bottom - 3) == HTBOTTOMLEFT, String::new());
            chk("the middle doesn't resize", !matches!(hit(xm, ym), HTLEFT | HTRIGHT | HTBOTTOM | HTTOP | HTBOTTOMLEFT | HTBOTTOMRIGHT), String::new());
            v.t_act(c, "settings");
            BAD_FRAME.store(bad, Ordering::Relaxed);
            Some(0.8)
        }
        2 => {
            let top = (c.ui.menu_top + 10.0).max(60.0);
            chk("Settings: the top above the header drags the window", c.ui.hit_kind(c.ui.w * 0.5, top * 0.4) == crate::ui::HitKind::Caption, String::new());
            let ty = top + 17.0;
            let mut found = false;
            let mut x = c.ui.w * 0.2;
            while x < c.ui.w * 0.8 {
                if c.ui.hit_kind(x, ty) == crate::ui::HitKind::Caption {
                    found = true;
                    break;
                }
                x += 8.0;
            }
            chk("Settings: a gap of the header drags the window", found, String::new());
            let done = (0..c.ui.nodes.len()).find(|&i| c.ui.alive(i) && c.ui.n(i).shown && c.ui.n(i).name == "Done").map(|i| c.ui.n(i).rect);
            chk("Settings: the Done button doesn't", done.map(|r| c.ui.hit_kind(r.cx(), r.y + r.h / 2.0) != crate::ui::HitKind::Caption).unwrap_or(false), String::new());
            let total = BAD_FRAME.load(Ordering::Relaxed) + bad;
            util::log(&format!("test framecheck: {}", if total == 0 { "ok" } else { "FAILED" }));
            util::log("test framecheck end");
            v.t_close_settings(c);
            c.acts.push(Act::Close);
            None
        }
        _ => None,
    }
}

static BAD_FRAME: AtomicU32 = AtomicU32::new(0);

// ------------------------------------------------------------------------------------- a real browser behind
// `--test browserreal` (VISIBLE, 5 Dec 2026, the user's point 1 as they did it: whitescreen.im). Firefox with a fresh
// profile of its own (in --out; the user's own Firefox and profile are not touched) shows a local page behind the
// viewer (kept on top): magenta; a click on the page (beside the viewer) makes it full screen white; 0.8 s later it
// turns red and at 1.6 s white again, all while full screen; a click leaves full screen (magenta). 5 times. Each
// change must reach the glass within 1.5 s.

const FF_PAGE: &str = r#"<!doctype html><html><head><meta charset="utf-8"><title>FV2 full page</title><style>html,body{margin:0;height:100%;background:#c828c8;cursor:default}</style></head><body>
<script>
const probe=location.hash.includes('probe'), el=location.hash.includes('el');
// '#el': like whitescreen.im, one element of the page made full screen (a white box), not the whole page
const d=document.createElement('div'); d.style.cssText='width:100%;height:100%;background:#fff;display:none';
document.body.appendChild(d);
const b=el?d:document.body;
document.addEventListener('click',()=>{ if(document.fullscreenElement){document.exitFullscreen();} else if(el){d.style.display='block'; d.requestFullscreen();} else {document.documentElement.requestFullscreen();} });
document.addEventListener('keydown',e=>{ if(e.key=='h'){ b.style.cursor='none'; document.body.style.cursor='none'; } });
document.addEventListener('fullscreenchange',()=>{
  if(document.fullscreenElement){ b.style.background='#fff'; if(probe) return;
    setTimeout(()=>{ if(document.fullscreenElement) b.style.background='#e6281e'; },800);
    setTimeout(()=>{ if(document.fullscreenElement) b.style.background='#fff'; },1600);
  } else { if(el){d.style.display='none'; document.body.style.cursor='default';} else b.style.background='#c828c8'; b.style.cursor='default'; }
});
</script></body></html>"#;

const FF_PREFS: &str = r#"user_pref("browser.shell.checkDefaultBrowser", false);
user_pref("browser.startup.homepage_override.mstone", "ignore");
user_pref("browser.aboutwelcome.enabled", false);
user_pref("trailhead.firstrun.didSeeAboutWelcome", true);
user_pref("datareporting.policy.dataSubmissionEnabled", false);
user_pref("datareporting.healthreport.uploadEnabled", false);
user_pref("toolkit.telemetry.reportingpolicy.firstRun", false);
user_pref("app.update.auto", false);
user_pref("full-screen-api.warning.timeout", 0);
user_pref("full-screen-api.transition-duration.enter", "0 0");
user_pref("full-screen-api.transition-duration.leave", "0 0");
user_pref("browser.tabs.warnOnClose", false);
user_pref("browser.sessionstore.resume_from_crash", false);
user_pref("browser.preonboarding.enabled", false);
user_pref("termsofuse.acceptedVersion", 999);
user_pref("termsofuse.currentVersion", 999);
user_pref("termsofuse.minimumVersion", 1);
user_pref("termsofuse.acceptedDate", "1735689600000");
user_pref("termsofuse.bypassNotification", true);
user_pref("datareporting.policy.dataSubmissionPolicyBypassNotification", true);
user_pref("browser.startup.homepage_override.once", "");
user_pref("startup.homepage_welcome_url", "");
user_pref("browser.newtabpage.activity-stream.feeds.section.topstories", false);
"#;

fn find_ff(pid: u32) -> HWND {
    struct F {
        pid: u32,
        h: HWND,
    }
    extern "system" fn each(h: HWND, lp: LPARAM) -> windows::core::BOOL {
        unsafe {
            let f = &mut *(lp.0 as *mut F);
            let mut p = 0u32;
            GetWindowThreadProcessId(h, Some(&mut p));
            let mut cls = [0u16; 64];
            let n = GetClassNameW(h, &mut cls);
            let mut t = [0u16; 256];
            let tn = GetWindowTextW(h, &mut t);
            let title = String::from_utf16_lossy(&t[..tn.max(0) as usize]);
            let _ = f.pid;
            let _ = p;
            if IsWindowVisible(h).as_bool() && String::from_utf16_lossy(&cls[..n as usize]) == "MozillaWindowClass" && title.contains(util::arg("--ff-title").as_deref().unwrap_or("FV2 full page")) {
                f.h = h;
                return windows::core::BOOL(0);
            }
            windows::core::BOOL(1)
        }
    }
    let mut f = F { pid, h: HWND::default() };
    unsafe {
        let _ = EnumWindows(Some(each), LPARAM(&mut f as *mut F as isize));
    }
    f.h
}

// The user's own case (5 Dec): whitescreen.im in Firefox behind the viewer (kept on top); a click on the page's
// screen makes it full screen white. The viewer sits at the left (0, 160, 800 x 600), Firefox fills the screen behind
// it. Without `--ff-click X,Y` the page is only grabbed (to find where to click). With it, 5 times: the click, the glass
// watched for 6 s (when did it turn white, if late: when the cursor hid itself?), Esc, the glass watched again.
fn real_page(run: &mut Run, our: HWND, ff: HWND) {
    unsafe {
        // `--our X,Y,W,H`: the viewer's place (the user's screenshot: 420, 125, 1600 x 675, past the screen's right
        // edge); `--ff-max 1`: Firefox maximized (as the user's)
        let o: Vec<i32> = util::arg("--our").map(|v| v.split(',').filter_map(|p| p.trim().parse().ok()).collect()).unwrap_or_default();
        let (ox, oy, ow, oh) = if o.len() == 4 { (o[0], o[1], o[2], o[3]) } else { (0, 160, 800, 600) };
        // (with `--ff-pre`: the viewer out of the way first, so the click reaches the consent box's X)
        if util::arg("--ff-pre").is_some() {
            let _ = SetWindowPos(our, Some(HWND_TOPMOST), 0, 700, 300, 200, SWP_NOACTIVATE);
        } else {
            let _ = SetWindowPos(our, Some(HWND_TOPMOST), ox, oy, ow, oh, SWP_NOACTIVATE);
        }
        if util::arg("--ff-max").is_some() {
            let _ = ShowWindow(ff, SW_MAXIMIZE);
            let _ = SetWindowPos(ff, Some(our), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        } else {
            let _ = ShowWindow(ff, SW_RESTORE);
            let _ = SetWindowPos(ff, Some(our), 0, 0, 1920, 1040, SWP_SHOWWINDOW);
        }
    }
    std::thread::sleep(Duration::from_millis(6000));
    save_rect(0, 0, 1920, 1040, "real_page");
    let Some((cx, cy)) = util::arg("--ff-click").and_then(|v| {
        let mut it = v.split(',').filter_map(|p| p.trim().parse::<i32>().ok());
        Some((it.next()?, it.next()?))
    }) else {
        log("real page: grabbed (real_page.png); no --ff-click");
        return;
    };
    // `--ff-pre X,Y`: a click first (the consent box's close X: no consent given); `--ff-key 1`: the page's own F key
    // for full screen (cx, cy then only focuses the page)
    if let Some((x, y)) = util::arg("--ff-pre").and_then(|v| {
        let mut it = v.split(',').filter_map(|p| p.trim().parse::<i32>().ok());
        Some((it.next()?, it.next()?))
    }) {
        click(x, y);
        std::thread::sleep(Duration::from_millis(1500));
        save_rect(0, 0, 1920, 1040, "real_after_pre");
        let o: Vec<i32> = util::arg("--our").map(|v| v.split(',').filter_map(|p| p.trim().parse().ok()).collect()).unwrap_or_default();
        let (ox, oy, ow, oh) = if o.len() == 4 { (o[0], o[1], o[2], o[3]) } else { (0, 160, 800, 600) };
        unsafe {
            let _ = SetWindowPos(our, Some(HWND_TOPMOST), ox, oy, ow, oh, SWP_NOACTIVATE);
        }
        std::thread::sleep(Duration::from_millis(1500));
    }
    let by_key = util::arg("--ff-key").is_some();
    if by_key {
        click(cx, cy);
        std::thread::sleep(Duration::from_millis(800));
    }
    save_rect(0, 0, 1920, 1040, "real_page2");
    save_window(our, "real_start");
    let before = run.read_g();
    log(&format!("real page: the glass before {before:06x} ({:?})", class(before)));
    let probe = util::arg("--probe").and_then(|v| v.parse::<u32>().ok());
    // `--stale-probe 1`: the glass is stale already (Firefox maximized: it keeps a dark old picture over the light
    // page; fresh it reads ~5b5555, stale ~2e2a2a): does the trigger make it show the page? 4 times, 2.5 s apart.
    if util::arg("--stale-probe").is_some() {
        let k = probe.unwrap_or(0);
        let fresh = |c: u32| (c & 0xff) > 0x48;
        let mut got = 0;
        for n in 1..=4 {
            let c0 = run.read_g();
            if fresh(c0) {
                log(&format!("stale probe {k} #{n}: the glass is already fresh ({c0:06x})"));
                std::thread::sleep(Duration::from_millis(2500));
                continue;
            }
            let t = Instant::now();
            trigger(k, our, ff, cx, cy);
            let mut when = None;
            while t.elapsed().as_secs_f64() < 1.5 {
                if fresh(run.read_g()) {
                    when = Some(t.elapsed().as_secs_f64() * 1000.0);
                    break;
                }
                pump(4);
            }
            match when {
                Some(ms) => {
                    got += 1;
                    log(&format!("stale probe {k} #{n}: stale ({c0:06x}); after the trigger the glass showed the page in {ms:.0} ms ({:06x})", run.read_g()));
                }
                None => log(&format!("stale probe {k} #{n}: stale ({c0:06x}); still stale 1.5 s after the trigger ({:06x})", run.read_g())),
            }
            if n == 1 {
                save_rect(0, 0, 1920, 1080, &format!("stale_screen_{k}"));
            }
            std::thread::sleep(Duration::from_millis(1000));
        }
        log(&format!("stale probe {k}: the trigger refreshed the glass {got} times"));
        return;
    }
    let (mut ok, mut late, mut stale) = (0, 0, 0);
    let reps = if probe.is_some() { 3 } else { 5 };
    for n in 1..=reps {
        if by_key {
            key(0x46);
        } else {
            click(cx, cy);
        }
        let t = Instant::now();
        let mut first = None;
        let mut shot = false;
        let mut poked = false;
        while t.elapsed().as_secs_f64() < 6.0 {
            let c = run.read_g();
            if class(c) == Cls::Grey && (c & 0xff) > 90 {
                first = Some(t.elapsed().as_secs_f64() * 1000.0);
                break;
            }
            if t.elapsed().as_millis() > 700 && !shot {
                shot = true;
                log(&format!("real page {n}: at 700 ms the glass still shows {c:06x} ({:?})", class(c)));
                save_window(our, &format!("real_stale{n}"));
                save_rect(0, 0, 1920, 1080, &format!("real_screen{n}"));
            }
            if let (Some(k), true, false) = (probe, t.elapsed().as_millis() > 900, poked) {
                poked = true;
                log(&format!("real page {n}: trigger {k} at {:.0} ms", t.elapsed().as_secs_f64() * 1000.0));
                trigger(k, our, ff, cx, cy);
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        match first {
            Some(ms) if ms <= 700.0 => {
                ok += 1;
                log(&format!("real page {n}: full screen white reached the glass in {ms:.0} ms"));
            }
            Some(ms) => {
                late += 1;
                log(&format!("real page {n}: full screen white reached the glass LATE, in {ms:.0} ms ({:06x})", run.read_g()));
            }
            None => {
                stale += 1;
                log(&format!("real page {n}: full screen white NEVER reached the glass in 6 s ({:06x})", run.read_g()));
            }
        }
        // (does it stay white? the user saw the old page come back / stay until the cursor hid itself)
        let t = Instant::now();
        let mut odd = Vec::new();
        while t.elapsed().as_secs_f64() < 2.5 {
            let c = run.read_g();
            if !(class(c) == Cls::Grey && (c & 0xff) > 90) && odd.len() < 6 {
                odd.push(format!("{:.0} ms {c:06x}", t.elapsed().as_secs_f64() * 1000.0));
            }
            if n == 1 && t.elapsed().as_millis() > 1200 && t.elapsed().as_millis() < 1210 {
                save_window(our, "real_white1");
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        if first.is_some() {
            log(&format!("real page {n}: the next 2.5 s the glass left white {} times{}", odd.len(), if odd.is_empty() { String::new() } else { format!(" ({})", odd.join(", ")) }));
        }
        key(0x1B);
        let t = Instant::now();
        let mut back = None;
        while t.elapsed().as_secs_f64() < 3.0 {
            let c = run.read_g();
            if !(class(c) == Cls::Grey && (c & 0xff) > 90) {
                back = Some(t.elapsed().as_secs_f64() * 1000.0);
                break;
            }
            std::thread::sleep(Duration::from_millis(4));
        }
        log(&format!("real page {n}: after Esc the glass left white in {}", back.map(|m| format!("{m:.0} ms")).unwrap_or("- (STALE 3 s)".into())));
        std::thread::sleep(Duration::from_millis(800));
    }
    log(&format!("real page (trigger {}): {ok} of {reps} in time (700 ms), {late} late, {stale} never", probe.map(|k| k.to_string()).unwrap_or("-".into())));
    log(&format!("browser real: {}", if ok == reps { "ok" } else { "FAILED" }));
}

/// The probe's triggers on the real page (see probe_part for what each is).
fn trigger(k: u32, our: HWND, ff: HWND, px: i32, py: i32) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let r = win_rect(our);
    let flash = |x: i32, y: i32, w: i32, h: i32, a: u8| {
        let f = popup(x, y, w, h, a);
        pump(150);
        unsafe {
            let _ = DestroyWindow(f);
        }
    };
    match k {
        // Firefox's own right-click menu on the page left of the viewer, then Esc
        3 => {
            mouse(150, 500, MOUSE_EVENT_FLAGS(0));
            std::thread::sleep(Duration::from_millis(30));
            mouse(150, 500, MOUSEEVENTF_RIGHTDOWN);
            std::thread::sleep(Duration::from_millis(30));
            mouse(150, 500, MOUSEEVENTF_RIGHTUP);
            std::thread::sleep(Duration::from_millis(400));
            key(0x1B);
            std::thread::sleep(Duration::from_millis(100));
            mouse(px, py, MOUSE_EVENT_FLAGS(0));
        }
        4 => flash(100, 300, 220, 300, 255),
        5 => flash(100, 300, 220, 300, 1),
        6 => flash(r.left, r.top, r.right - r.left, r.bottom - r.top, 1),
        10 => flash(r.left + 2, r.top + 2, 1, 1, 1),
        11 => unsafe {
            let f = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
            let _ = SetWindowPos(our, None, r.left + 1, r.top, 0, 0, f);
            let _ = SetWindowPos(our, None, r.left, r.top, 0, 0, f);
        },
        12 => unsafe {
            // the cursor hidden for a moment (ours: only while over our own window; the user's page hid its own)
            let _ = ShowCursor(false);
            std::thread::sleep(Duration::from_millis(50));
            let _ = ShowCursor(true);
        },
        13 => unsafe {
            // Firefox's window brought to the top of its band and back under the viewer (z-order only)
            let _ = SetWindowPos(ff, Some(our), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        },
        1 => {
            mouse(px + 1, py, MOUSE_EVENT_FLAGS(0));
            std::thread::sleep(Duration::from_millis(16));
            mouse(px, py, MOUSE_EVENT_FLAGS(0));
        }
        7 => unsafe {
            let _ = RedrawWindow(Some(ff), None, None, RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN);
        },
        8 => unsafe {
            let _ = SetWindowPos(ff, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
        },
        9 => {
            let _ = unsafe { PostMessageW(Some(our), WM_APP + 49, WPARAM(0), LPARAM(0)) };
        }
        _ => {}
    }
}

fn key(vk: u16) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    unsafe {
        let k = |f: KEYBD_EVENT_FLAGS| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk), wScan: 0, dwFlags: f, time: 0, dwExtraInfo: 0 } } };
        SendInput(&[k(KEYBD_EVENT_FLAGS(0)), k(KEYEVENTF_KEYUP)], std::mem::size_of::<INPUT>() as i32);
    }
}

/// A plain popup (a window of the test's own thread; `alpha` 255 = solid white like a menu, 1 = all but clear).
fn popup(x: i32, y: i32, w: i32, h: i32, alpha: u8) -> HWND {
    unsafe {
        let inst = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default();
        let ex = WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT;
        let f = CreateWindowExW(ex, w!("STATIC"), w!(""), WS_POPUP | WINDOW_STYLE(0x0E /* SS_WHITERECT */), x, y, w, h, None, None, Some(inst.into()), None).unwrap_or_default();
        let _ = SetLayeredWindowAttributes(f, COLORREF(0), alpha, LWA_ALPHA);
        let _ = SetWindowPos(f, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
        f
    }
}

fn pump(ms: u64) {
    let t = Instant::now();
    while t.elapsed().as_millis() < ms as u128 {
        unsafe {
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

/// The glass shows `want` within `ms`? (the time it took)
fn wait_glass(run: &Run, want: u32, ms: f64) -> Option<f64> {
    let t = Instant::now();
    let wc = want_of(want);
    loop {
        let e = t.elapsed().as_secs_f64() * 1000.0;
        if class(run.read_g()) == wc {
            return Some(e);
        }
        if e > ms {
            return None;
        }
        pump(4);
    }
}

// 5 Dec report: the glass DID show the Firefox page as soon as the mouse cursor hid itself (the page went full
// screen) or when Firefox's right-click menu opened, and about 1 in 5 times it updated instantly. What do those two
// moments change? Each trigger: the page goes full screen white (and back to magenta); when the glass has not followed
// after 700 ms, the trigger, then up to 1 s for the glass. The diagnostic triggers (the cursor, Firefox's own menu, a
// solid menu-sized popup) show WHAT refreshes; the others are what FastViewer could do itself.
fn probe_part(run: &mut Run, our: HWND, ff: HWND, px: i32, py: i32) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let r = client(our);
    // (a right click / a menu-sized popup well left of the viewer: Firefox's menu opens down and right of the click)
    let (mx, my) = (r.left - 300, r.top + 60);
    let names = [
        "nothing (control)",
        "the mouse moved 1 px",
        "the page hides the cursor (key h)",
        "Firefox's right-click menu",
        "a solid white popup the size of a menu, beside the viewer",
        "an all-but-clear popup the size of a menu, beside the viewer",
        "an all-but-clear popup over the whole viewer",
        "Firefox's window redrawn (RedrawWindow)",
        "Firefox's frame changed (SWP_FRAMECHANGED)",
        "the viewer's acrylic off and on",
    ];
    let only = util::arg("--probe").and_then(|v| v.parse::<usize>().ok()).filter(|&v| v < names.len());
    let mut summary = Vec::new();
    for (k, name) in names.iter().enumerate() {
        if only.is_some_and(|o| o != k) {
            continue;
        }
        let (mut instant, mut caught, mut missed) = (0, 0, 0);
        let mut times = Vec::new();
        for rep in 1..=3 {
            for (state, col) in [("full screen white", WHITE), ("back to the magenta page", MAGENTA)] {
                click(px, py);
                // (the cursor rests on the page, as the user's did)
                if let Some(ms) = wait_glass(run, col, 700.0) {
                    instant += 1;
                    log(&format!("probe {k} rep {rep}, {state}: followed by itself in {ms:.0} ms"));
                    pump(300);
                    continue;
                }
                let t = Instant::now();
                let mut tmp = HWND::default();
                match k {
                    1 => {
                        mouse(px + 1, py, MOUSE_EVENT_FLAGS(0));
                        pump(16);
                        mouse(px, py, MOUSE_EVENT_FLAGS(0));
                    }
                    2 => key(0x48),
                    3 => {
                        mouse(mx, my, MOUSE_EVENT_FLAGS(0));
                        pump(30);
                        mouse(mx, my, MOUSEEVENTF_RIGHTDOWN);
                        pump(30);
                        mouse(mx, my, MOUSEEVENTF_RIGHTUP);
                    }
                    4 => tmp = popup(mx, my, 220, 300, 255),
                    5 => tmp = popup(mx, my, 220, 300, 1),
                    6 => tmp = popup(r.left, r.top, r.right - r.left, r.bottom - r.top, 1),
                    7 => unsafe {
                        let _ = RedrawWindow(Some(ff), None, None, RDW_INVALIDATE | RDW_ERASE | RDW_FRAME | RDW_ALLCHILDREN);
                    },
                    8 => unsafe {
                        let _ = SetWindowPos(ff, None, 0, 0, 0, 0, SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER);
                    },
                    9 => {
                        let _ = unsafe { PostMessageW(Some(our), WM_APP + 49, WPARAM(0), LPARAM(0)) };
                    }
                    _ => {}
                }
                let got = wait_glass(run, col, 1000.0).map(|_| t.elapsed().as_secs_f64() * 1000.0);
                if !tmp.is_invalid() {
                    unsafe {
                        let _ = DestroyWindow(tmp);
                    }
                }
                if k == 3 {
                    key(0x1B);
                    pump(150);
                    mouse(px, py, MOUSE_EVENT_FLAGS(0));
                }
                match got {
                    Some(ms) => {
                        caught += 1;
                        times.push(ms);
                        log(&format!("probe {k} rep {rep}, {state}: stale at 700 ms; after the trigger the glass followed in {ms:.0} ms"));
                    }
                    None => {
                        missed += 1;
                        log(&format!("probe {k} rep {rep}, {state}: stale at 700 ms; STILL STALE 1 s after the trigger"));
                        if rep == 1 {
                            save_window(our, &format!("probe{k}-{}", if col == WHITE { "white" } else { "magenta" }));
                        }
                        // (let it settle before the next change)
                        let _ = wait_glass(run, col, 2500.0);
                    }
                }
                pump(300);
            }
        }
        let worst = times.iter().cloned().fold(0.0, f64::max);
        let line = format!("probe {k} ({name}): followed by itself {instant}, after the trigger {caught} (worst {worst:.0} ms), still stale {missed}");
        log(&line);
        summary.push(line);
    }
    for l in summary {
        log(&format!("summary: {l}"));
    }
}

fn click(x: i32, y: i32) {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    mouse(x, y, MOUSE_EVENT_FLAGS(0));
    std::thread::sleep(Duration::from_millis(60));
    mouse(x, y, MOUSEEVENTF_LEFTDOWN);
    std::thread::sleep(Duration::from_millis(40));
    mouse(x, y, MOUSEEVENTF_LEFTUP);
}

fn browser_thread(our: isize) {
    let our = HWND(our as _);
    let mut run = Run { our, live: false, mini: false, checks: 0, stale: 0, worst: 0.0, edges: 0, edge_bad: 0, b_on: false, fs_checks: 0, fs_stale: 0, fs_worst: 0.0, flicker: 0 };
    let out = util::arg("--out").unwrap_or_else(|| ".".into());
    let dir = std::path::Path::new(&out);
    let page = dir.join("fullpage.html");
    let prof = dir.join("ffprofile");
    let _ = std::fs::create_dir_all(&prof);
    let _ = std::fs::write(&page, FF_PAGE);
    // `--ff-defaults 1`: Firefox's own full-screen fade to black and "now full screen" notice left on (as the user's)
    let prefs: String = if util::arg("--ff-defaults").is_some() {
        FF_PREFS.lines().filter(|l| !l.contains("full-screen-api")).map(|l| format!("{l}
")).collect()
    } else {
        FF_PREFS.to_string()
    };
    let _ = std::fs::write(prof.join("user.js"), prefs);
    let probing = util::arg("--probe").is_some();
    let url = format!(
        "file:///{}#{}{}",
        page.to_string_lossy().replace('\\', "/"),
        if probing { "probe" } else { "" },
        if util::arg("--fs-element").is_some() { "-el" } else { "" }
    );
    let ff = r"C:\Program Files\Mozilla Firefox\firefox.exe";
    // `--ff-url`: a real page (whitescreen.im, the user's case) instead of the test page
    let real = util::arg("--ff-url");
    let url = real.clone().unwrap_or(url);
    let child = std::process::Command::new(ff).args(["-no-remote", "-new-instance", "-profile"]).arg(&prof).arg(&url).spawn();
    let Ok(mut child) = child else {
        log("browser: Firefox did not start");
        DONE.store(true, Ordering::Relaxed);
        return;
    };
    let t0 = Instant::now();
    let mut h = HWND::default();
    while t0.elapsed().as_secs_f64() < 20.0 {
        h = find_ff(child.id());
        if !h.is_invalid() {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    if h.is_invalid() {
        log("browser: no Firefox window");
        let _ = child.kill();
        DONE.store(true, Ordering::Relaxed);
        return;
    }
    if real.is_some() {
        real_page(&mut run, our, h);
        unsafe {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        std::thread::sleep(Duration::from_millis(500));
        let _ = child.kill();
        unsafe {
            let _ = SetWindowPos(our, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        DONE.store(true, Ordering::Relaxed);
        return;
    }
    let r = client(our);
    unsafe {
        let _ = SetWindowPos(our, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        let _ = ShowWindow(h, SW_RESTORE);
        let _ = SetWindowPos(h, Some(our), r.left - 300, r.top - 120, (r.right - r.left) + 600, (r.bottom - r.top) + 240, SWP_SHOWWINDOW);
    }
    std::thread::sleep(Duration::from_millis(2500));
    // (the live glass, --backdrop 5: the window is left out of screen captures; its glass is read from the picture it hands over)
    run.live = crate::backdrop::mode() == 5;
    if run.live {
        let (x, y) = run.g();
        crate::backdrop::set_probe(x - r.left, y - r.top);
    }
    // (5 Dec, batch 5: a fresh profile showed Firefox's "Welcome" dialog over the page, which dimmed it and took the
    // clicks: batches 3 - 5 never had the page full screen. The page beside the viewer must be the plain magenta.)
    let (px, py) = (r.left - 150, (r.top + r.bottom) / 2);
    save_rect(r.left - 300, r.top - 100, 300, (r.bottom - r.top) + 200, "browser_beside");
    let beside = pixel(px, py);
    log(&format!("browser: the page beside the viewer shows {beside:06x} ({:?})", class(beside)));
    if class(beside) != Cls::Magenta || (beside & 0xff) < 150 {
        log("browser: the page is not the plain magenta (a Firefox dialog over it?): the test stops");
        unsafe {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        std::thread::sleep(Duration::from_millis(500));
        let _ = child.kill();
        log("browser real: FAILED");
        DONE.store(true, Ordering::Relaxed);
        return;
    }
    run.expect("browser: the page (magenta) behind the viewer", MAGENTA, Instant::now());
    save_window(our, "browser_start");
    if probing {
        probe_part(&mut run, our, h, px, py);
        unsafe {
            let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        std::thread::sleep(Duration::from_millis(500));
        let _ = child.kill();
        unsafe {
            let _ = SetWindowPos(our, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        DONE.store(true, Ordering::Relaxed);
        return;
    }
    let (mut n_ok, mut n_all, mut worst) = (0, 0, 0.0f64);
    let mut count = |r: Option<f64>| {
        n_all += 1;
        if let Some(ms) = r {
            n_ok += 1;
            worst = worst.max(ms);
        }
    };
    for n in 1..=5 {
        let t = Instant::now();
        click(px, py);
        count(run.expect(&format!("browser {n}: the page went full screen white"), WHITE, t));
        count(run.expect(&format!("browser {n}: the full-screen page turned red"), RED, Instant::now()));
        count(run.expect(&format!("browser {n}: and white again"), WHITE, Instant::now()));
        std::thread::sleep(Duration::from_millis(400));
        let t = Instant::now();
        click(px, py);
        count(run.expect(&format!("browser {n}: the page left full screen"), MAGENTA, t));
        std::thread::sleep(Duration::from_millis(500));
    }
    unsafe {
        // (the window's own process: the launcher has handed over)
        let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
    }
    flicker_check(&mut run);
    let _ = child.kill();
    unsafe {
        let _ = SetWindowPos(our, Some(HWND_NOTOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    log(&format!(
        "browser (nudge {}, every {} ms): {n_ok} of {n_all} changes followed live (worst {worst:.0} ms), {} STALE; flicker {} odd samples",
        crate::window::glass_poke_kind(),
        util::arg("--glass-poke-every").unwrap_or_else(|| "-".into()),
        n_all - n_ok,
        run.flicker
    ));
    log(&format!("browser real: {}", if n_ok == n_all && run.flicker == 0 { "ok" } else { "FAILED" }));
    DONE.store(true, Ordering::Relaxed);
}

pub fn browserreal(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let h = HWND(v.t_hwnd() as _);
    match step {
        1 => {
            let look = util::arg("--looks").unwrap_or_else(|| "Glass".into());
            v.t_set_look(c, &look);
            front(h);
            if v.t_player().map(|p| !p.playing()).unwrap_or(false) {
                v.t_toggle_play(c);
            }
            log(&format!("browserreal: look {look}, nudge {}", crate::window::glass_poke_kind()));
            let our = h.0 as isize;
            std::thread::spawn(move || browser_thread(our));
            Some(1.0)
        }
        _ if DONE.load(Ordering::Relaxed) || step > 500 => {
            util::log("test browserreal end");
            c.acts.push(Act::Close);
            None
        }
        _ => Some(0.25),
    }
}
