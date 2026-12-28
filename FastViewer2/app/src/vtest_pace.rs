// How evenly a screen is fed (27 Dec 2026: a 240 Hz main screen and a 144 Hz one beside it).
// `Cam`: records a screen, every refresh of it (Desktop Duplication). The graphics card makes each picture small (every
// point = the mean of 8 x 8 pixels), so even 240 a second are all looked at. Also used by vtest_two.rs (full screen).
// `--test pace --show [--aside] --on-screen <n>`: a visible test, on a folder with p*.mp4 and q_photo.png
// (tests\two\pace, made by tests\two\make-pace.sh). On that screen it measures: each video's pictures in refreshes of the
// screen, zooming, the Info pane, scrolling Settings, dragging a picture; and that a window standing still draws nothing.
use crate::screens::Screen;
use crate::util;
use crate::viewer::Viewer;
use crate::vtest_two::{cursor, foreign, nth, raise};
use crate::window::{Act, Ctx};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::Interface;

pub const STEP: usize = 8;
const RING: usize = 24;

pub struct Shot {
    /// When the screen showed it (seconds, the PC's clock).
    pub at: f64,
    /// Pictures the screen showed since the last one that were not seen.
    pub missed: u64,
    pub px: Vec<[u8; 3]>,
}
pub struct Cam {
    dup: IDXGIOutputDuplication,
    ctx: ID3D11DeviceContext,
    mips: ID3D11Texture2D,
    view: ID3D11ShaderResourceView,
    ring: Vec<ID3D11Texture2D>,
    wait: std::collections::VecDeque<(usize, f64, u64)>,
    next: usize,
    pub cols: usize,
    pub rows: usize,
    freq: f64,
}
impl Cam {
    pub fn new(scr: &Screen) -> windows::core::Result<Cam> {
        use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
        use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
        unsafe {
            let f: IDXGIFactory1 = CreateDXGIFactory1()?;
            let mut found = None;
            let mut a = 0;
            while let Ok(ad) = f.EnumAdapters1(a) {
                let mut o = 0;
                while let Ok(out) = ad.EnumOutputs(o) {
                    if out.GetDesc()?.Monitor.0 as isize == scr.mon {
                        found = Some((ad.clone(), out));
                    }
                    o += 1;
                }
                a += 1;
            }
            let Some((ad, output)) = found else { return Err(windows::core::Error::from(E_FAIL)) };
            let (mut device, mut ctx) = (None, None);
            D3D11CreateDevice(&ad, D3D_DRIVER_TYPE_UNKNOWN, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut ctx))?;
            let (device, ctx) = (device.unwrap(), ctx.unwrap());
            let dup = output.cast::<IDXGIOutput1>()?.DuplicateOutput(&device)?;
            let (w, h) = ((scr.full.right - scr.full.left) as u32, (scr.full.bottom - scr.full.top) as u32);
            let one = DXGI_SAMPLE_DESC { Count: 1, Quality: 0 };
            let d = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 4, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: one, Usage: D3D11_USAGE_DEFAULT, BindFlags: (D3D11_BIND_RENDER_TARGET.0 | D3D11_BIND_SHADER_RESOURCE.0) as u32, CPUAccessFlags: 0, MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32 };
            let mut mips = None;
            device.CreateTexture2D(&d, None, Some(&mut mips))?;
            let mips = mips.unwrap();
            let mut view = None;
            device.CreateShaderResourceView(&mips, None, Some(&mut view))?;
            let (cols, rows) = (w as usize / STEP, h as usize / STEP);
            let d = D3D11_TEXTURE2D_DESC { Width: cols as u32, Height: rows as u32, MipLevels: 1, Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, MiscFlags: 0, ..d };
            let mut ring = Vec::new();
            for _ in 0..RING {
                let mut t = None;
                device.CreateTexture2D(&d, None, Some(&mut t))?;
                ring.push(t.unwrap());
            }
            let mut q = 0i64;
            let _ = windows::Win32::System::Performance::QueryPerformanceFrequency(&mut q);
            let mut task = 0u32;
            let _ = windows::Win32::System::Threading::AvSetMmThreadCharacteristicsW(windows::core::w!("Capture"), &mut task);
            Ok(Cam { dup, ctx, mips, view: view.unwrap(), ring, wait: Default::default(), next: 0, cols, rows, freq: q as f64 })
        }
    }
    /// Takes what the screen shows next (waits up to 50 ms) and gives back a picture taken a little earlier, or None.
    /// `quiet`: nothing new came.
    pub fn next(&mut self) -> windows::core::Result<(Option<Shot>, bool)> {
        unsafe {
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut res = None;
            let mut quiet = false;
            match self.dup.AcquireNextFrame(50, &mut info, &mut res) {
                Ok(()) => {
                    if info.LastPresentTime != 0 {
                        let tex: ID3D11Texture2D = res.as_ref().unwrap().cast()?;
                        self.ctx.CopySubresourceRegion(&self.mips, 0, 0, 0, 0, &tex, 0, None);
                        self.ctx.GenerateMips(&self.view);
                        self.ctx.CopySubresourceRegion(&self.ring[self.next], 0, 0, 0, 0, &self.mips, 3, None);
                        self.ctx.Flush();
                        self.wait.push_back((self.next, info.LastPresentTime as f64 / self.freq, info.AccumulatedFrames.saturating_sub(1) as u64));
                        self.next = (self.next + 1) % RING;
                    }
                    drop(res);
                    self.dup.ReleaseFrame()?;
                }
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => quiet = true,
                Err(e) => return Err(e),
            }
            // (read two pictures later: the graphics card has it ready then, so nothing is waited for)
            if self.wait.len() > if quiet { 0 } else { 2 } {
                let (i, at, missed) = self.wait.pop_front().unwrap();
                let mut m = D3D11_MAPPED_SUBRESOURCE::default();
                self.ctx.Map(&self.ring[i], 0, D3D11_MAP_READ, 0, Some(&mut m))?;
                let mut px = Vec::with_capacity(self.cols * self.rows);
                for y in 0..self.rows {
                    let row = std::slice::from_raw_parts((m.pData as *const u8).add(y * m.RowPitch as usize), self.cols * 4);
                    px.extend(row.chunks_exact(4).map(|p| [p[2], p[1], p[0]]));
                }
                self.ctx.Unmap(&self.ring[i], 0);
                return Ok((Some(Shot { at, missed, px }), false));
            }
            Ok((None, quiet))
        }
    }
}

/// Looks all the time whether another program's window lies over the test (its own thread: too slow for the recorder).
pub fn watch_foreign(scr: Screen, stop: Arc<AtomicBool>) -> Arc<AtomicBool> {
    let f = Arc::new(AtomicBool::new(false));
    let g = f.clone();
    let _ = std::thread::Builder::new().name("other windows".into()).spawn(move || {
        while !stop.load(Ordering::Relaxed) {
            g.store(foreign(&scr), Ordering::Relaxed);
            std::thread::sleep(std::time::Duration::from_millis(6));
        }
    });
    f
}
/// Looks 100 times a second whether the active window is one of ours (`--aside`: it must never be). (looks, ours)
pub static ACTIVE: (AtomicU64, AtomicU64) = (AtomicU64::new(0), AtomicU64::new(0));
pub fn watch_active(stop: Arc<AtomicBool>) {
    let _ = std::thread::Builder::new().name("active window".into()).spawn(move || {
        while !stop.load(Ordering::Relaxed) {
            let mut pid = 0;
            unsafe {
                GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid));
            }
            ACTIVE.0.fetch_add(1, Ordering::Relaxed);
            if pid == std::process::id() {
                ACTIVE.1.fetch_add(1, Ordering::Relaxed);
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    });
}

/// How many refreshes the player itself gave each picture since player::TRACE was started.
pub fn picks(fps: f64, allow: f64) -> (bool, String) {
    let t = crate::player::TRACE.lock().unwrap().take().unwrap_or_default();
    let n = t.len().max(2);
    let hz = (n - 1) as f64 / (t.last().map(|x| x.0).unwrap_or(1.0) - t.first().map(|x| x.0).unwrap_or(0.0)).max(1e-9);
    let each = hz / fps.max(1.0);
    let mut count = std::collections::BTreeMap::<usize, usize>::new();
    let mut last = None;
    for (i, x) in t.iter().enumerate().filter(|x| x.1.3) {
        if let Some(l) = last.replace(i) {
            *count.entry(i - l).or_default() += 1;
        }
        let _ = x;
    }
    // (how much the wake-ups and the sound's clock tremble, ms: the middle change from one to the next)
    let shake = |f: &dyn Fn(usize) -> f64| {
        let mut d: Vec<f64> = (1..t.len()).map(|i| (f(i) - f(i - 1)).abs() * 1000.0).collect();
        d.sort_by(|a, b| a.partial_cmp(b).unwrap());
        (d.get(d.len() / 2).copied().unwrap_or(0.0), d.get(d.len() * 99 / 100).copied().unwrap_or(0.0))
    };
    let (w, s) = (shake(&|i| t[i].0 - i as f64 / hz), shake(&|i| t[i].1 - t[i].0));
    let odd: usize = count.iter().filter(|(g, _)| (**g as f64) < (each - 0.02).floor() || (**g as f64) > (each + 0.02).ceil()).map(|x| x.1).sum();
    let ok = odd as f64 <= allow && t.len() > 100;
    (ok, format!("{fps:.3} fps at {hz:.1} Hz, {each:.2} refreshes each: {count:?}, uneven {odd}; wake-ups tremble {:.3} (99 %: {:.3}) ms, the sound's clock {:.3} ({:.3}) ms", w.0, w.1, s.0, s.1))
}

#[derive(Default)]
struct Rec {
    trouble: Option<String>,
    /// The part of the screen that is looked at (screen pixels); None = not measuring.
    at: Option<RECT>,
    last: Vec<[u8; 3]>,
    /// When it changed.
    times: Vec<f64>,
    missed: u64,
    broken_off: Option<&'static str>,
}
struct Run {
    scr: Screen,
    rec: Arc<Mutex<Rec>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    plan: Vec<(String, f64)>,
    at: usize,
    mouse: (i32, i32),
    cycles: u64,
    bad: u32,
    hz: f64,
    sheet: isize,
    t0: f64,
}
static RUN: Mutex<Option<Run>> = Mutex::new(None);

fn log(s: &str) {
    util::log(&format!("test pace: {s}"));
}

fn record(scr: Screen, stop: Arc<AtomicBool>, rec: Arc<Mutex<Rec>>) -> windows::core::Result<()> {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
    }
    let mut cam = Cam::new(&scr)?;
    let other = watch_foreign(scr, stop.clone());
    while !stop.load(Ordering::Relaxed) {
        let (shot, _) = cam.next()?;
        let mut r = rec.lock().unwrap();
        if r.at.is_some() && other.load(Ordering::Relaxed) {
            r.broken_off = Some("another window came over the test");
        }
        let (Some(s), Some(a)) = (shot, r.at) else { continue };
        let c = |v: i32, from: i32| (v - from) as usize;
        let (x0, x1) = (c(a.left, scr.full.left).div_ceil(STEP), c(a.right, scr.full.left) / STEP);
        let (y0, y1) = (c(a.top, scr.full.top).div_ceil(STEP), c(a.bottom, scr.full.top) / STEP);
        let mut now = Vec::with_capacity((x1 - x0) * (y1 - y0));
        for y in y0..y1.min(cam.rows) {
            now.extend_from_slice(&s.px[y * cam.cols + x0..y * cam.cols + x1.min(cam.cols)]);
        }
        r.missed += s.missed;
        if r.last.len() == now.len() && r.last != now {
            r.times.push(s.at);
        }
        r.last = now;
    }
    Ok(())
}

/// The picture's middle part (no controls there), in screen pixels.
fn middle(v: &Viewer, c: &Ctx, x: (f32, f32), y: (f32, f32)) -> RECT {
    let b = v.t_mini_box(c.ui);
    let (w, h) = ((b.right - b.left) as f32, (b.bottom - b.top) as f32);
    RECT { left: b.left + (w * x.0) as i32, right: b.left + (w * x.1) as i32, top: b.top + (h * y.0) as i32, bottom: b.top + (h * y.1) as i32 }
}

/// The real mouse's way: a move every millisecond, from its own thread (`turn`: wheel steps instead, 40 ms apart).
fn hand(hwnd: HWND, a: (i32, i32), b: (i32, i32), secs: f64, turn: bool) {
    let h = hwnd.0 as isize;
    let _ = std::thread::Builder::new().name("hand".into()).spawn(move || unsafe {
        let hwnd = HWND(h as _);
        let lp = |p: (i32, i32)| LPARAM(((p.1 as u32 & 0xffff) << 16 | (p.0 as u32 & 0xffff)) as isize);
        let post = |m: u32, w: usize, l: LPARAM| {
            let _ = PostMessageW(Some(hwnd), m, WPARAM(w), l);
        };
        post(WM_MOUSEMOVE, 0, lp(a));
        let t0 = std::time::Instant::now();
        if turn {
            let mut sp = POINT { x: a.0, y: a.1 };
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut sp);
            while t0.elapsed().as_secs_f64() < secs {
                post(WM_MOUSEWHEEL, (-120i16 as u16 as usize) << 16, lp((sp.x, sp.y)));
                std::thread::sleep(std::time::Duration::from_millis(40));
            }
            return;
        }
        crate::vtest_ops::hold(true);
        post(WM_LBUTTONDOWN, 1, lp(a));
        let mut last = 0.0;
        while last < secs {
            let t = t0.elapsed().as_secs_f64();
            if t - last >= 0.001 {
                last = t;
                let k = (t / secs).min(1.0);
                post(WM_MOUSEMOVE, 1, lp((a.0 + ((b.0 - a.0) as f64 * k) as i32, a.1 + ((b.1 - a.1) as f64 * k) as i32)));
            }
            std::hint::spin_loop();
        }
        crate::vtest_ops::hold(false);
        post(WM_LBUTTONUP, 0, lp(b));
    });
}

#[allow(clippy::too_many_arguments)]
fn r_new(scr: Screen, rec: Arc<Mutex<Rec>>, stop: Arc<AtomicBool>, thread: Option<std::thread::JoinHandle<()>>, plan: Vec<(String, f64)>, sheet: isize) -> Run {
    Run { scr, rec, stop, thread, plan, at: 0, mouse: cursor(), cycles: 0, bad: 0, hz: util::monitor_hz(scr.mon) as f64, sheet, t0: 0.0 }
}
fn begin(r: Run, n: usize) -> Option<f64> {
    let s = &r.scr;
    log(&format!("screen {n}: {}x{} at {:.0} %, {} Hz", s.full.right - s.full.left, s.full.bottom - s.full.top, s.scale * 100.0, r.hz));
    *RUN.lock().unwrap() = Some(r);
    Some(0.5)
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    if step == 1 {
        if !v.t_shown_is_cur() || v.t_listing() {
            return None;
        }
        let n = util::arg("--on-screen").and_then(|s| s.parse().ok()).unwrap_or(1usize);
        let Some(s) = nth(n) else {
            log("that screen isn't there FAIL");
            util::log("test pace end");
            c.acts.push(Act::Close);
            return Some(10.0);
        };
        // (640 high: a zoomed 3:2 picture is wider than the window then and can be dragged both ways. In 480 it could only go
        // up and down, about 108 pixels a second: no more new pictures than that, on any screen. 28 Dec 2026)
        // (it was on whichever screen the run put it: this move is the one to another refresh rate)
        let (w, h) = ((1200.0 * s.scale) as i32, (640.0 * s.scale) as i32);
        let at = (s.work.left + (s.work.right - s.work.left - w) / 2, s.work.top + (s.work.bottom - s.work.top - h) / 2);
        c.acts.push(Act::Call(Box::new(move |h_| unsafe {
            let _ = SetWindowPos(h_, None, at.0, at.1, w, h, SWP_NOZORDER | SWP_NOACTIVATE);
        })));
        raise(c);
        let rec = Arc::new(Mutex::new(Rec::default()));
        let stop = Arc::new(AtomicBool::new(false));
        watch_active(stop.clone());
        let sheet = unsafe { crate::vtest_two::sheet(c.hwnd, &s) };
        let (r2, s2) = (rec.clone(), stop.clone());
        let thread = std::thread::Builder::new()
            .name("screen recorder".into())
            .spawn(move || {
                std::thread::sleep(std::time::Duration::from_millis(700));
                if let Err(e) = record(s, s2, r2.clone()) {
                    r2.lock().unwrap().trouble = Some(format!("{e:?}"));
                }
            })
            .ok();
        let mut plan: Vec<(String, f64)> = vec![("under".into(), 1.2)];
        let mut p = |w: &str, t: f64| plan.push((w.into(), t));
        for f in util::arg("--clips").unwrap_or_else(|| "p24.mp4,p25.mp4,p30.mp4,p50.mp4,p60.mp4".into()).split(',') {
            p(&format!("go {f}"), 1.6);
            p("play", 1.6);
            p("start pic", util::arg("--secs").and_then(|s| s.parse().ok()).unwrap_or(4.0));
            p(&format!("video {f}"), 0.1);
            p("pause", 0.2);
        }
        p("still", 0.6);
        p("start all", 2.5);
        p("nothing a paused video", 0.1);
        if util::flag("--short") {
            plan.push(("still".into(), 0.1));
            return begin(r_new(s, rec, stop, thread, plan, sheet), n);
        }
        p("go q_photo.png", 1.2);
        p("nobars", 1.0);
        for _ in 0..2 {
            p("start pic", 0.02);
            p("zoomin", 0.45);
            p("anim zooming in", 0.05);
        }
        p("start pic", 0.02);
        p("drag", 1.0);
        p("anim dragging a zoomed picture", 0.3);
        p("start pic", 0.02);
        p("fit", 0.5);
        p("anim back to the whole picture", 0.1);
        p("start right", 0.02);
        p("info", 0.6);
        p("anim the Info pane", 0.4);
        p("info", 0.8);
        // (Settings' first page scrolls only a few pixels in 640: its slowing end was judged as if it were the scrolling)
        p("low", 0.4);
        p("settings", 1.2);
        p("start pic", 0.02);
        p("turn", 1.0);
        p("anim scrolling Settings", 0.6);
        p("closesettings", 1.2);
        p("nobars", 1.2);
        p("start all", 2.5);
        p("nothing a photo", 0.1);
        return begin(r_new(s, rec, stop, thread, plan, sheet), n);
    }
    let mut g = RUN.lock().unwrap();
    let Some(r) = g.as_mut() else { return Some(10.0) };
    crate::vtest_two::mouse_check(&r.scr, r.mouse, || r.rec.lock().unwrap().broken_off = Some("the mouse was moved"));
    let off = r.rec.lock().unwrap().broken_off;
    let trouble = r.rec.lock().unwrap().trouble.clone();
    if off.is_some() || trouble.is_some() || r.at >= r.plan.len() {
        r.stop.store(true, Ordering::Relaxed);
        if let Some(t) = r.thread.take() {
            let _ = t.join();
        }
        unsafe {
            let _ = DestroyWindow(HWND(r.sheet as _));
        }
        if let Some(t) = &trouble {
            log(&format!("the recorder failed: {t}"));
        }
        if let Some(w) = off {
            log(&format!("STOPPED: {w}"));
        }
        crate::vtest_two::say_active("pace");
        log(if r.bad == 0 && off.is_none() && trouble.is_none() { "all ok" } else { "FAIL" });
        *g = None;
        util::log("test pace end");
        c.acts.push(Act::Close);
        return Some(10.0);
    }
    let (what, wait) = r.plan[r.at].clone();
    r.at += 1;
    let (cmd, rest) = what.split_once(' ').unwrap_or((&what, ""));
    let mut say = |r: &mut Run, ok: bool, s: String| {
        r.bad += !ok as u32;
        log(&format!("{} {s}", if ok { "ok" } else { "FAILED" }));
    };
    match cmd {
        "under" => {
            raise(c);
            let sh = r.sheet;
            c.acts.push(Act::Call(Box::new(move |h| unsafe {
                let _ = SetWindowPos(HWND(sh as _), Some(h), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            })));
        }
        "go" => {
            for _ in 0..v.t_files() {
                if v.t_cur_name() == rest {
                    break;
                }
                v.t_step(c, 1);
            }
        }
        "play" | "pause" => {
            if v.t_player().map(|p| p.playing()).unwrap_or(false) != (cmd == "play") {
                v.t_toggle_play(c);
            }
            v.t_bars(c.ui, false);
        }
        "nobars" => v.t_bars(c.ui, false),
        "low" => {
            let s = r.scr;
            let (w, h) = ((1200.0 * s.scale) as i32, (480.0 * s.scale) as i32);
            c.acts.push(Act::Call(Box::new(move |h_| unsafe {
                let _ = SetWindowPos(h_, None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            })));
        }
        "still" => v.t_bars(c.ui, false),
        "info" | "zoomin" | "fit" | "settings" => v.t_act(c, cmd),
        "closesettings" => v.t_close_settings(c),
        "drag" | "turn" => {
            let s = c.ui.scale;
            let (w, h) = (c.ui.w * s, c.ui.h * s);
            let p = |x: f32, y: f32| ((w * x) as i32, (h * y) as i32);
            hand(c.hwnd, p(0.6, 0.6), p(0.35, 0.42), 0.8, cmd == "turn");
        }
        "start" => {
            let at = match rest {
                "all" => middle(v, c, (0.0, 1.0), (0.0, 1.0)),
                // (where the Info pane comes)
                "right" => middle(v, c, (0.72, 0.98), (0.2, 0.8)),
                _ => middle(v, c, (0.2, 0.8), (0.25, 0.75)),
            };
            *crate::player::TRACE.lock().unwrap() = Some(Vec::new());
            r.cycles = util::cycles();
            r.t0 = crate::anim::clock();
            let mut q = r.rec.lock().unwrap();
            (q.at, q.missed) = (Some(at), 0);
            q.last.clear();
            q.times.clear();
        }
        "video" | "anim" | "nothing" => {
            let (t, missed) = {
                let mut q = r.rec.lock().unwrap();
                q.at = None;
                (std::mem::take(&mut q.times), q.missed)
            };
            // (the time between two changes, in refreshes of this screen)
            let gaps: Vec<u32> = t.windows(2).map(|w| ((w[1] - w[0]) * r.hz).round() as u32).collect();
            let mut count = std::collections::BTreeMap::<u32, u32>::new();
            gaps.iter().for_each(|&g| *count.entry(g).or_default() += 1);
            let list = count.iter().map(|(g, n)| format!("{g} x{n}")).collect::<Vec<_>>().join(", ");
            let cpu = (util::cycles() - r.cycles) as f64 / (crate::anim::clock() - r.t0) / 1e6;
            match cmd {
                "video" => {
                    let exact = picks(v.t_player().map(|p| p.fps()).unwrap_or(0.0), 0.0);
                    log(&format!("   chosen: {}", exact.1));
                    let fps = v.t_player().map(|p| p.fps()).unwrap_or(0.0);
                    let each = r.hz / fps.max(1.0);
                    let odd: u32 = count.iter().filter(|(g, _)| (**g as f64) < (each - 0.02).floor() || (**g as f64) > (each + 0.02).ceil()).map(|x| *x.1).sum();
                    // (with two screens of different rates Windows itself shows a few pictures in a hundred one refresh
                    // late, whatever the moment they are handed over; what the player chose must be exact)
                    let far: u32 = count.iter().filter(|(g, _)| (**g as f64) < (each - 0.02).floor() - 1.0 || (**g as f64) > (each + 0.02).ceil() + 1.0).map(|x| *x.1).sum();
                    let ok = gaps.len() as f64 > 3.5 * fps && far == 0 && odd as f64 <= gaps.len() as f64 * 0.06 && exact.0;
                    say(r, ok, format!("{rest}: {fps:.3} pictures a second, each should stay {each:.2} refreshes; seen: {list}; {odd} uneven of {}; recorder missed {missed}; {cpu:.0} M cycles/s", gaps.len()));
                }
                "nothing" => say(r, t.is_empty(), format!("{rest} stands still: the screen changed {} times in 2.5 s; {cpu:.2} M cycles/s", t.len())),
                _ => {
                    // (the first 60 %: near its end an animation moves less than a point a refresh)
                    let n = (gaps.len() as f64 * 0.6) as usize;
                    let ones = gaps[..n].iter().filter(|&&g| g <= 1).count();
                    let span = if n > 0 { t[n] - t[0] } else { 1.0 };
                    let rate = n as f64 / span;
                    say(r, n >= 8 && rate > r.hz * 0.85, format!("{rest}: {rate:.0} new pictures a second of {:.0} ({ones} of {n} one refresh apart; {list}); recorder missed {missed}", r.hz));
                }
            }
        }
        _ => log(&format!("unknown step {what}")),
    }
    Some(wait)
}
