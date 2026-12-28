// `--test switchflash [--front]` (phase 4a round 3): no flat or black frame while switching.
// 1.x showed one black frame on every video-to-video switch from 1.31.0 until 1.32.1 (its test: Hunt1321.cs,
// --case switchflash --front). This is the same test for 2.0, and wider:
//   video to video (the settings' autoplay decides: playing or paused), photo to video, video to photo,
//   the grid opened and closed, the mini player in and out, the window resized.
// What the window shows is watched all the time, only inside this window's own viewing area (70 from the sides, 60
// from the top, 120 from the bottom; the middle 140 x 140 is left out: the play button), and any picture of ONE
// colour there (brightness spread under 4 of 255: a black or background flash; real pictures never are) fails the
// test. Pictures of such a frame and of the frames before and after it are saved as flat_*.png.
//   --front : the screen itself is recorded frame by frame (Windows' Desktop Duplication: every frame the screen
//             showed). Only this window's area is copied out of a frame, and only while nothing covers the window.
//             The test window must be in front: a real-screen test.
//   hidden  : the window's own composed picture is fetched over and over (PrintWindow, some hundred times a
//             second at best): not every frame, but a flash that comes with every switch is caught.
// Also counted (both ways): frames the renderer handed over with nothing on the stage (no picture drawn and no
// video in the window) while a file was shown.
// Start it on a video in a folder of videos with a photo among them (tests\flash).
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::core::Interface;

#[derive(Default)]
pub struct RecStats {
    pub ran: bool,
    pub trouble: Option<String>,
    pub frames: u64,
    pub flat: u64,
    pub covered: u64,
    /// Frames not judged because the window had just moved or changed its size.
    pub moving: u64,
    pub saved: u32,
    pub flat_at: Vec<String>,
    /// What the test is doing right now, and per such label: (frames, flat ones).
    pub tag: String,
    pub by_tag: BTreeMap<String, (u64, u64)>,
}

pub struct Recorder {
    stop: Arc<AtomicBool>,
    pub stats: Arc<Mutex<RecStats>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Recorder {
    pub fn start(hwnd: isize, out: String, front: bool) -> Recorder {
        let stop = Arc::new(AtomicBool::new(false));
        let stats = Arc::new(Mutex::new(RecStats::default()));
        let (s2, st2) = (stop.clone(), stats.clone());
        let thread = std::thread::Builder::new()
            .name("screen recorder".into())
            .spawn(move || {
                let r = unsafe { if front { run_front(hwnd, &out, &s2, &st2) } else { run_hidden(hwnd, &out, &s2, &st2) } };
                if let Err(e) = r {
                    st2.lock().unwrap().trouble = Some(format!("{e:?}"));
                }
            })
            .ok();
        Recorder { stop, stats, thread }
    }
    pub fn tag(&self, t: &str) {
        self.stats.lock().unwrap().tag = t.to_string();
    }
    pub fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// The part of the window that is watched, in screen pixels (None = too small to judge), and whether another
/// window is in front of it anywhere.
unsafe fn area(hwnd: HWND) -> (Option<RECT>, bool) {
    use windows::Win32::Graphics::Gdi::ClientToScreen;
    use windows::Win32::UI::WindowsAndMessaging::{GA_ROOT, GetAncestor, GetClientRect, IsIconic, IsWindowVisible, WindowFromPoint};
    unsafe {
        let mut c = RECT::default();
        if GetClientRect(hwnd, &mut c).is_err() {
            return (None, true);
        }
        let mut p = POINT::default();
        let _ = ClientToScreen(hwnd, &mut p);
        let a = RECT { left: p.x + 70, top: p.y + 60, right: p.x + c.right - 70, bottom: p.y + c.bottom - 120 };
        if a.right - a.left < 40 || a.bottom - a.top < 40 {
            return (None, false);
        }
        let mut covered = !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool();
        for q in [POINT { x: (a.left + a.right) / 2, y: (a.top + a.bottom) / 2 }, POINT { x: a.left + 5, y: a.top + 5 }, POINT { x: a.right - 5, y: a.bottom - 5 }, POINT { x: a.left + 5, y: a.bottom - 5 }, POINT { x: a.right - 5, y: a.top + 5 }] {
            if GetAncestor(WindowFromPoint(q), GA_ROOT) != hwnd {
                covered = true;
            }
        }
        (Some(a), covered)
    }
}

/// Judges one picture of the watched area (BGRA rows of `pitch` bytes) and keeps the books.
struct Judge {
    out: String,
    t0: std::time::Instant,
    prev: Option<(Vec<u8>, usize, usize)>,
    pending: Option<String>,
}
impl Judge {
    fn new(out: &str) -> Judge {
        Judge { out: out.to_string(), t0: std::time::Instant::now(), prev: None, pending: None }
    }
    unsafe fn frame(&mut self, px: *const u8, pitch: usize, w: usize, h: usize, covered: bool, stats: &Mutex<RecStats>) {
        unsafe {
            let (cx, cy) = (w / 2, h / 2);
            let (sw, sh) = (w / 4, h / 4);
            let (mut sum, mut sum2, mut n) = (0f64, 0f64, 0u32);
            let mut small = vec![0u8; sw * sh * 4];
            let mut y = 0;
            while y < h {
                let row = std::slice::from_raw_parts(px.add(y * pitch), w * 4);
                if y % 4 == 0 && y / 4 < sh {
                    for x in 0..sw {
                        let (o, i) = ((y / 4 * sw + x) * 4, x * 16);
                        small[o..o + 3].copy_from_slice(&row[i..i + 3]);
                        small[o + 3] = 255;
                    }
                }
                if y % 6 == 0 {
                    let mut x = 0;
                    while x < w {
                        // (the middle: the play button of a paused video)
                        if !(x.abs_diff(cx) < 70 && y.abs_diff(cy) < 70) {
                            let i = x * 4;
                            let l = 0.114 * row[i] as f64 + 0.587 * row[i + 1] as f64 + 0.299 * row[i + 2] as f64;
                            sum += l;
                            sum2 += l * l;
                            n += 1;
                        }
                        x += 6;
                    }
                }
                y += 2;
            }
            if n == 0 {
                return;
            }
            let mean = sum / n as f64;
            let spread = (sum2 / n as f64 - mean * mean).max(0.0).sqrt();
            let mut s = stats.lock().unwrap();
            s.frames += 1;
            let tag = s.tag.clone();
            s.by_tag.entry(tag.clone()).or_insert((0, 0)).0 += 1;
            if covered {
                s.covered += 1;
                self.prev = None;
                return;
            }
            let ms = self.t0.elapsed().as_millis();
            if spread < 4.0 {
                s.flat += 1;
                s.by_tag.entry(tag.clone()).or_insert((0, 0)).1 += 1;
                s.flat_at.push(format!("{ms} ms, {tag} (brightness {mean:.0})"));
                if s.saved < 20 {
                    s.saved += 1;
                    let name = format!("flat{:03}_{ms}", s.flat);
                    if let Some((p, pw, ph)) = &self.prev {
                        save_png(&format!("{}\\{name}_a_before.png", self.out), p, *pw, *ph);
                    }
                    save_png(&format!("{}\\{name}_b_flat.png", self.out), &small, sw, sh);
                    self.pending = Some(name);
                }
            } else if let Some(name) = self.pending.take() {
                save_png(&format!("{}\\{name}_c_after.png", self.out), &small, sw, sh);
            }
            self.prev = Some((small, sw, sh));
        }
    }
}

pub fn save_png(path: &str, bgra: &[u8], w: usize, h: usize) {
    use windows::Win32::Graphics::Imaging::*;
    let _ = (|| -> windows::core::Result<()> {
        unsafe {
            let wic: IWICImagingFactory = windows::Win32::System::Com::CoCreateInstance(&CLSID_WICImagingFactory, None, windows::Win32::System::Com::CLSCTX_INPROC_SERVER)?;
            let src = wic.CreateBitmapFromMemory(w as u32, h as u32, &GUID_WICPixelFormat32bppBGRA, (w * 4) as u32, bgra)?;
            let st = wic.CreateStream()?;
            st.InitializeFromFilename(&windows::core::HSTRING::from(path), windows::Win32::Foundation::GENERIC_WRITE.0)?;
            let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
            enc.Initialize(&st, WICBitmapEncoderNoCache)?;
            let mut fr = None;
            enc.CreateNewFrame(&mut fr, std::ptr::null_mut())?;
            let fr = fr.unwrap();
            fr.Initialize(None)?;
            fr.WriteSource(&src, std::ptr::null())?;
            fr.Commit()?;
            enc.Commit()?;
            Ok(())
        }
    })();
}

/// The screen itself, frame by frame (Desktop Duplication). Only this window's watched area is copied out of a
/// frame; a frame taken while another window is in front is counted as covered and not judged or kept.
unsafe fn run_front(hwnd: isize, out: &str, stop: &AtomicBool, stats: &Mutex<RecStats>) -> windows::core::Result<()> {
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
    use windows::Win32::Graphics::Dxgi::*;
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        let hwnd = HWND(hwnd as _);
        let (mut device, mut ctx) = (None, None);
        D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, windows::Win32::Foundation::HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut ctx))?;
        let (device, ctx) = (device.unwrap(), ctx.unwrap());
        let adapter = device.cast::<IDXGIDevice>()?.GetAdapter()?;
        // the screen the window is on
        let mut wr = RECT::default();
        let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(hwnd, &mut wr);
        let (wx, wy) = ((wr.left + wr.right) / 2, (wr.top + wr.bottom) / 2);
        let mut output = adapter.EnumOutputs(0)?;
        let mut i = 0;
        while let Ok(o) = adapter.EnumOutputs(i) {
            let d = o.GetDesc()?.DesktopCoordinates;
            if wx >= d.left && wx < d.right && wy >= d.top && wy < d.bottom {
                output = o;
                break;
            }
            i += 1;
        }
        let desk = output.GetDesc()?.DesktopCoordinates;
        let dup = output.cast::<IDXGIOutput1>()?.DuplicateOutput(&device)?;
        stats.lock().unwrap().ran = true;
        let mut judge = Judge::new(out);
        let mut staging: Option<(ID3D11Texture2D, u32, u32)> = None;
        // The window's place can change between asking for it and the frame that comes (the mini player jumps to a
        // corner and back, a resize): a frame taken then would show the OLD place, where by now something else is
        // (30 Nov: two dark "flat" frames exactly when the mini player left: the old place, not FastViewer). So: for
        // 100 ms after the area changed only the part inside both the old and the new area is looked at (nothing if
        // they don't share one), and a frame is dropped if the area is another one right after it was taken.
        let mut last: Option<RECT> = None;
        let mut before: Option<RECT> = None;
        let mut changed = std::time::Instant::now();
        while !stop.load(Ordering::Relaxed) {
            let (a, covered) = area(hwnd);
            let Some(a) = a else {
                last = None;
                std::thread::sleep(std::time::Duration::from_millis(15));
                continue;
            };
            let whole = a;
            if last != Some(whole) {
                before = last;
                last = Some(whole);
                changed = std::time::Instant::now();
            }
            let settling = changed.elapsed() < std::time::Duration::from_millis(100);
            let a = match (settling, before) {
                (false, _) => a,
                (true, Some(b)) => RECT { left: a.left.max(b.left), top: a.top.max(b.top), right: a.right.min(b.right), bottom: a.bottom.min(b.bottom) },
                (true, None) => RECT::default(),
            };
            let a = RECT { left: a.left.max(desk.left), top: a.top.max(desk.top), right: a.right.min(desk.right), bottom: a.bottom.min(desk.bottom) };
            let (w, h) = ((a.right - a.left).max(0) as u32, (a.bottom - a.top).max(0) as u32);
            if w < 40 || h < 40 {
                if settling {
                    stats.lock().unwrap().moving += 1;
                    judge.prev = None;
                }
                std::thread::sleep(std::time::Duration::from_millis(8));
                continue;
            }
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut res = None;
            match dup.AcquireNextFrame(100, &mut info, &mut res) {
                Ok(()) => {}
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => continue,
                Err(e) => return Err(e),
            }
            // (only the pointer moved: no new picture)
            if info.LastPresentTime == 0 || covered {
                let _ = dup.ReleaseFrame();
                if covered && info.LastPresentTime != 0 {
                    let mut s = stats.lock().unwrap();
                    s.frames += 1;
                    s.covered += 1;
                    judge.prev = None;
                }
                continue;
            }
            let copied = (|| -> windows::core::Result<()> {
                let tex: ID3D11Texture2D = res.as_ref().unwrap().cast()?;
                if staging.as_ref().map(|s| s.1 < w || s.2 < h).unwrap_or(true) {
                    let d = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, MiscFlags: 0 };
                    let mut t = None;
                    device.CreateTexture2D(&d, None, Some(&mut t))?;
                    staging = Some((t.unwrap(), w, h));
                }
                // only the window's own area leaves the frame
                let b = D3D11_BOX { left: (a.left - desk.left) as u32, top: (a.top - desk.top) as u32, front: 0, right: (a.right - desk.left) as u32, bottom: (a.bottom - desk.top) as u32, back: 1 };
                ctx.CopySubresourceRegion(&staging.as_ref().unwrap().0, 0, 0, 0, 0, &tex, 0, Some(&b));
                Ok(())
            })();
            let _ = dup.ReleaseFrame();
            copied?;
            // still the same place, still nothing in front? (else this frame may show something else there)
            let (again, cov2) = area(hwnd);
            if again != Some(whole) || cov2 {
                let mut s = stats.lock().unwrap();
                s.frames += 1;
                s.moving += 1;
                judge.prev = None;
                continue;
            }
            let st = &staging.as_ref().unwrap().0;
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            if ctx.Map(st, 0, D3D11_MAP_READ, 0, Some(&mut m)).is_ok() {
                judge.frame(m.pData as *const u8, m.RowPitch as usize, w as usize, h as usize, false, stats);
                ctx.Unmap(st, 0);
            }
        }
        Ok(())
    }
}

/// Hidden: the window's own composed picture, fetched over and over (never anything else on the screen).
unsafe fn run_hidden(hwnd: isize, out: &str, stop: &AtomicBool, stats: &Mutex<RecStats>) -> windows::core::Result<()> {
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        let hwnd = HWND(hwnd as _);
        stats.lock().unwrap().ran = true;
        let mut judge = Judge::new(out);
        while !stop.load(Ordering::Relaxed) {
            let Some((px, w, h)) = util::grab_pixels(hwnd) else {
                std::thread::sleep(std::time::Duration::from_millis(10));
                continue;
            };
            let (w, h) = (w as usize, h as usize);
            if w < 180 || h < 220 {
                std::thread::sleep(std::time::Duration::from_millis(10));
                continue;
            }
            // the same watched area as on the real screen
            let (aw, ah) = (w - 140, h - 180);
            judge.frame(px.as_ptr().add(60 * w * 4 + 70 * 4), w * 4, aw, ah, false, stats);
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------- the test
struct Run {
    rec: Recorder,
    front: bool,
    plan: Vec<(&'static str, i32)>,
    at: usize,
    empty0: u64,
    bad_empty: Vec<String>,
    size0: RECT,
    kinds: BTreeMap<String, u32>,
}
static RUN: Mutex<Option<Run>> = Mutex::new(None);

fn log(s: &str) {
    util::log(&format!("test switchflash: {s}"));
}
fn check(bad: &mut u32, what: &str, ok: bool) {
    if !ok {
        *bad += 1;
    }
    log(&format!("{what}{}", if ok { "" } else { " FAIL" }));
}
fn kind(name: &str) -> &'static str {
    let n = name.to_lowercase();
    if [".mp4", ".mov", ".mkv", ".webm", ".avi", ".m4v"].iter().any(|e| n.ends_with(e)) {
        "video"
    } else if [".mp3", ".flac", ".wav", ".m4a", ".ogg", ".opus"].iter().any(|e| n.ends_with(e)) {
        "song"
    } else {
        "photo"
    }
}

/// `--test switchflash`.
pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let hwnd = v.t_hwnd();
    if step == 1 {
        if !v.t_shown_is_cur() || v.t_listing() {
            return None;
        }
        let front = util::flag("--front");
        let out = util::arg("--out").unwrap_or_else(|| ".".into());
        let playing = v.t_player().map(|p| p.playing()).unwrap_or(false);
        log(&format!("{} files; start on {} ({}); {}; window {:.0} x {:.0} at scale {:.2}", v.t_files(), v.t_cur_name(), if playing { "videos play" } else { "videos stay paused" }, if front { "recording the screen frame by frame" } else { "hidden: the window's own picture, sampled" }, c.ui.w, c.ui.h, c.ui.scale));
        let mut plan: Vec<(&'static str, i32)> = Vec::new();
        for _ in 0..20 {
            plan.push(("step", 1));
        }
        for _ in 0..10 {
            plan.push(("step", -1));
        }
        // the grid on a video and on a photo, the mini player on a video, the window's size on both
        plan.extend([("to video", 0), ("grid", 0), ("grid", 0), ("grid", 0), ("grid", 0), ("mini", 0), ("mini", 0), ("mini", 0), ("mini", 0)]);
        plan.extend([("size", 0), ("size", 1), ("size", 2), ("size", 3), ("size", 4), ("size", 5), ("size", 6), ("size", 7), ("size", 8)]);
        plan.extend([("to photo", 0), ("grid", 0), ("grid", 0), ("size", 0), ("size", 2), ("size", 4), ("size", 6), ("size", 8)]);
        let mut size0 = RECT::default();
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(HWND(hwnd as _), &mut size0);
        }
        let rec = Recorder::start(hwnd, out, front);
        rec.tag("start");
        *RUN.lock().unwrap() = Some(Run { rec, front, plan, at: 0, empty0: c.gfx.stats.stage_empty.load(Ordering::Relaxed), bad_empty: Vec::new(), size0, kinds: BTreeMap::new() });
        return Some(1.5);
    }
    let mut g = RUN.lock().unwrap();
    let Some(r) = g.as_mut() else { return Some(10.0) };
    // the renderer's own count for what was just done
    let empty = c.gfx.stats.stage_empty.load(Ordering::Relaxed);
    if empty != r.empty0 {
        let tag = r.rec.stats.lock().unwrap().tag.clone();
        r.bad_empty.push(format!("{} x {tag}", empty - r.empty0));
        r.empty0 = empty;
    }
    if r.at >= r.plan.len() {
        // the end
        r.rec.tag("end");
        r.rec.stop();
        let s = r.rec.stats.lock().unwrap();
        let mut bad = 0u32;
        let tags: Vec<String> = s.by_tag.iter().map(|(k, (f, fl))| format!("{k}: {f} frames{}", if *fl > 0 { format!(", {fl} FLAT") } else { String::new() })).collect();
        log(&format!("what was done: {}", r.kinds.iter().map(|(k, n)| format!("{k} {n}x")).collect::<Vec<_>>().join(", ")));
        log(&format!("watched: {}", tags.join("; ")));
        match &s.trouble {
            Some(t) => log(&format!("the recorder failed: {t}")),
            None => log(&format!("{} pictures judged, {} of one colour, {} covered by another window, {} left out (the window had just moved){}", s.frames, s.flat, s.covered, s.moving, if s.flat_at.is_empty() { String::new() } else { format!(" (one-colour pictures at {})", s.flat_at.iter().take(20).cloned().collect::<Vec<_>>().join("; ")) })),
        }
        check(&mut bad, "  no picture of one colour while switching, in the grid, in the mini player or while resizing", s.ran && s.trouble.is_none() && s.flat == 0);
        check(&mut bad, &format!("  the watching saw the window ({} pictures, {} covered)", s.frames, s.covered), s.frames > 100 && s.covered < s.frames / 10);
        check(&mut bad, &format!("  the renderer never handed over a frame with nothing on the stage{}", if r.bad_empty.is_empty() { String::new() } else { format!(" ({})", r.bad_empty.join("; ")) }), r.bad_empty.is_empty());
        log(&format!("switchflash{}: {}", if r.front { " (the real screen)" } else { " (hidden)" }, if bad == 0 { "all ok".to_string() } else { format!("{bad} FAIL") }));
        drop(s);
        *g = None;
        util::log("test switchflash end");
        c.acts.push(Act::Close);
        return Some(10.0);
    }
    let (what, n) = r.plan[r.at];
    r.at += 1;
    let from = kind(&v.t_cur_name());
    let playing = v.t_player().map(|p| p.playing()).unwrap_or(false);
    match what {
        "step" => {
            v.t_step(c, n);
            let to = kind(&v.t_cur_name());
            let tag = format!("{from} to {to}{}", if from == "video" { if playing { " (playing)" } else { " (paused)" } } else { "" });
            *r.kinds.entry(tag.clone()).or_insert(0) += 1;
            r.rec.tag(&tag);
            Some(0.7)
        }
        "to video" | "to photo" => {
            let want = if what == "to video" { "video" } else { "photo" };
            for _ in 0..v.t_files() {
                if kind(&v.t_cur_name()) == want {
                    break;
                }
                v.t_step(c, 1);
            }
            r.rec.tag(&format!("going to a {want}"));
            Some(0.9)
        }
        "grid" => {
            let tag = format!("grid opened / closed over a {from}");
            *r.kinds.entry(tag.clone()).or_insert(0) += 1;
            r.rec.tag(&tag);
            v.t_act(c, "grid");
            Some(0.7)
        }
        "mini" => {
            let tag = "mini player in / out".to_string();
            *r.kinds.entry(tag.clone()).or_insert(0) += 1;
            r.rec.tag(&tag);
            v.t_act(c, "mini");
            Some(0.9)
        }
        _ => {
            // the window's size, in steps (as a drag of its corner does), ending where it began
            let tag = format!("window resized over a {from}");
            *r.kinds.entry(tag.clone()).or_insert(0) += 1;
            r.rec.tag(&tag);
            let (w0, h0) = ((r.size0.right - r.size0.left) as f32, (r.size0.bottom - r.size0.top) as f32);
            let k = [1.0f32, 0.86, 0.72, 0.6, 0.72, 0.9, 1.1, 1.2, 1.0][(n as usize).min(8)];
            c.acts.push(Act::SetPos(RECT { left: r.size0.left, top: r.size0.top, right: r.size0.left + (w0 * k) as i32, bottom: r.size0.top + (h0 * k) as i32 }));
            Some(0.22)
        }
    }
}
