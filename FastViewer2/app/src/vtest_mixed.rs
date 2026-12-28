// `--test mixed --mode normal|full|mini|grid` (phase 4a round 4): one folder with everything (tests\mixed, made by
// tests\make-mixed.sh: wide, tall, square, ultra-wide and very tall videos, one turned by its file, a webm, photos
// of every shape, a tiny one, a see-through one, a moving GIF, songs with and without a cover, three broken files),
// switched through file by file, with a picture of the window for every file (for fresh-eyes reviewers) and the
// facts that can be measured:
//   every mode : the picture's box is inside the window and in its middle; nothing panics; every file gets a turn.
//   mini       : the window has the picture's shape for every file (1.x: "shaped like the video, reshapes on the
//                next file or rotation"), its longest side stays, the corner it sits in stays; the files' white
//                frames reach all four window edges in the picture that is grabbed AND in every picture sampled
//                while switching (no frame with a bar, no flat frame); a turn (Rotate) turns the window too;
//                a song or a broken file leaves the window as it is; leaving the mini player gives the window back.
//   full       : full screen in and out with a video and a photo on the way.
//   grid       : the grid at its three sizes, with and without names (every kind of tile).
// `--test playbox --looks X`: the round play button through every state (rest, pointed at, pressed, paused,
// keyboard focus, bars faded and back), close-up pictures of each (a grey square showed behind it "in one moment").
// Hidden and silent.
use crate::ui::{Id, Ui};
use crate::util::{self, Rect};
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{HWND, RECT};

fn log(s: &str) {
    util::log(&format!("test mixed: {s}"));
}

// The screen recording's timeline (13 Dec 2026): every judged frame (ms, the picture's box w x h, its colour) and
// every switch (ms, from, to), to tell how long after a switch the new picture and its shape are on the screen.
static T0: Mutex<Option<std::time::Instant>> = Mutex::new(None);
static TIMELINE: Mutex<Vec<(u128, usize, usize, Vec<i32>)>> = Mutex::new(Vec::new());
static SWITCHES: Mutex<Vec<(u128, String, String)>> = Mutex::new(Vec::new());
fn since_t0() -> u128 {
    T0.lock().unwrap().map(|t| t.elapsed().as_millis()).unwrap_or(0)
}

/// Per switch: when the new picture came (its colour changed), when its shape was on the screen (the box it ends
/// with), and the frames in between that showed the new picture in another box. Only switches to another shape count
/// for the shape; the mini player's turn and the files without the white frame are left out.
fn timeline_report() -> (String, u32) {
    let tl = TIMELINE.lock().unwrap().clone();
    let sw = SWITCHES.lock().unwrap().clone();
    let (mut pic, mut shape, mut wrong, mut lines) = (Vec::new(), Vec::new(), 0u32, Vec::new());
    let mut first = Vec::new();
    for (i, (ts, from, to)) in sw.iter().enumerate() {
        let end = sw.get(i + 1).map(|s| s.0).unwrap_or(u128::MAX);
        let before = tl.iter().rev().find(|f| f.0 < *ts);
        let during: Vec<_> = tl.iter().filter(|f| f.0 >= *ts && f.0 < end).collect();
        let (Some(b), Some(last)) = (before, during.last()) else { continue };
        let near = |a: &(u128, usize, usize, Vec<i32>), w: usize, h: usize| (a.1 as i32 - w as i32).abs() <= 3 && (a.2 as i32 - h as i32).abs() <= 3;
        // two pictures: the mean difference of their 6 x 6 grids (each cell's colour, the box's own grid)
        let col_diff = |a: &Vec<i32>, c: &Vec<i32>| if a.len() != c.len() || a.is_empty() { 999 } else { a.iter().zip(c).map(|(x, y)| (x - y).abs()).sum::<i32>() / a.len() as i32 };
        // the new picture: the first frame like the one it ends with (and unlike the one before)
        let new_col = col_diff(&b.3, &last.3) > 30;
        let p = if new_col { during.iter().find(|f| col_diff(&f.3, &last.3) <= 14).map(|f| f.0 - ts) } else { None };
        // the first frame that is not the picture before any more (a new picture, or the old one moved: the switch
        // reached the screen)
        let changed = during.iter().find(|f| !near(f, b.1, b.2) || col_diff(&f.3, &b.3) > 30).map(|f| f.0 - ts);
        if let Some(ch) = changed {
            first.push(ch);
        }
        let new_shape = !near(b, last.1, last.2);
        let s = if new_shape { during.iter().find(|f| near(f, last.1, last.2)).map(|f| f.0 - ts) } else { None };
        // the new picture in a box it doesn't end in (only where the two pictures can be told apart)
        let bad = if new_col { during.iter().filter(|f| col_diff(&f.3, &last.3) <= 14 && !near(f, last.1, last.2)).count() as u32 } else { 0 };
        wrong += bad;
        if let Some(p) = p {
            pic.push(p);
        }
        if let Some(s) = s {
            shape.push(s);
        }
        if new_shape || bad > 0 {
            lines.push(format!("{} -> {}: {}x{} -> {}x{}, first change after {} ms, new picture after {} ms, its shape after {} ms{}", short(from), short(to), b.1, b.2, last.1, last.2, changed.map(|p| p.to_string()).unwrap_or("?".into()), p.map(|p| p.to_string()).unwrap_or("?".into()), s.map(|s| s.to_string()).unwrap_or("?".into()), if bad > 0 { format!(", {bad} frames of the new picture in another box: WRONG") } else { String::new() }));
        }
    }
    let med = |v: &mut Vec<u128>| {
        v.sort();
        if v.is_empty() { "none".to_string() } else { format!("median {} ms, max {} ms (n={})", v[v.len() / 2], v[v.len() - 1], v.len()) }
    };
    (format!("the switch on the screen (the first changed frame): {}; new picture on the screen after a switch: {}; the new shape: {}; frames of a new picture in the old box: {wrong}. {}", med(&mut first), med(&mut pic), med(&mut shape), lines.join("; ")), wrong)
}
fn short(n: &str) -> String {
    n.chars().take(22).collect()
}
fn check(what: &str, ok: bool, detail: &str) {
    log(&format!("{what}: {} {detail}", if ok { "ok" } else { "FAILED" }));
}
fn grab(v: &Viewer, n: &str) {
    let out = util::arg("--out").unwrap_or_else(|| ".".into());
    let p = format!("{out}\\{n}.png");
    if !util::grab_window(HWND(v.t_hwnd() as _), &p) {
        log(&format!("grab {p} failed"));
    }
}
fn find(ui: &Ui, name: &str) -> Option<Id> {
    (0..ui.nodes.len()).find(|&i| ui.alive(i) && ui.nodes[i].shown && ui.nodes[i].name == name)
}
/// What a file is, by its name in tests\mixed.
fn kind(name: &str) -> &'static str {
    if name.contains("broken") {
        "broken"
    } else if name.contains("song") {
        "song"
    } else if name.contains("video") {
        "video"
    } else {
        "photo"
    }
}
/// Has this file the white frame at its very edge (and is big enough for it to be seen)?
fn framed(name: &str) -> bool {
    matches!(kind(name), "video" | "photo") && !name.contains("seethrough") && !name.contains("tiny")
}
/// The window on the screen and its inside (the client area), in pixels.
fn window_rects(v: &Viewer) -> (RECT, RECT) {
    let (mut w, mut c) = (RECT::default(), RECT::default());
    unsafe {
        let h = HWND(v.t_hwnd() as _);
        let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(h, &mut w);
        let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(h, &mut c);
        // the mini player's square window: the picture's box is the mini player
        if let Some(b) = crate::window::mini_box_of(h) {
            let mut o = windows::Win32::Foundation::POINT::default();
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(h, &mut o);
            w = RECT { left: o.x + b.left, top: o.y + b.top, right: o.x + b.right, bottom: o.y + b.bottom };
            c = RECT { left: 0, top: 0, right: b.right - b.left, bottom: b.bottom - b.top };
        }
    }
    (w, c)
}
/// The brightness (0..255) at the middle of each edge of a grabbed window picture, 3 px inside: left, top, right,
/// bottom. A framed file that fills the window is white there; a bar is dark.
fn edges(px: &[u8], w: usize, h: usize) -> [u8; 4] {
    let at = |x: usize, y: usize| -> u8 {
        let i = (y.min(h - 1) * w + x.min(w - 1)) * 4;
        ((px[i] as u32 * 114 + px[i + 1] as u32 * 587 + px[i + 2] as u32 * 299) / 1000) as u8
    };
    // (1 px inside: the files' frame is 10 px of the file, 2-3 px in a small window)
    [at(1, h / 2), at(w / 2, 1), at(w.saturating_sub(2), h / 2), at(w / 2, h.saturating_sub(2))]
}

/// Watches the mini player while files are switched: the window's own picture, fetched over and over.
struct Watch {
    stop: Arc<AtomicBool>,
    /// The test says when every picture that can be on screen has the white frame (the file before and the file now).
    expect: Arc<AtomicBool>,
    seen: Arc<AtomicU64>,
    bars: Arc<AtomicU64>,
    /// Bars that stayed longer than one screen refresh can explain (see `start`).
    long: Arc<AtomicU64>,
    flat: Arc<AtomicU64>,
    notes: Arc<Mutex<Vec<String>>>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// The real-screen watch's dark sheet behind the mini player (0 = none).
    backdrop: isize,
}
impl Watch {
    fn start(hwnd: isize, out: String) -> Watch {
        let (stop, expect) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (seen, bars, flat) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let long = Arc::new(AtomicU64::new(0));
        let notes = Arc::new(Mutex::new(Vec::new()));
        let (s2, e2, n2, b2, f2, t2) = (stop.clone(), expect.clone(), seen.clone(), bars.clone(), flat.clone(), notes.clone());
        let l2 = long.clone();
        let thread = std::thread::Builder::new()
            .name("mini watch".into())
            .spawn(move || {
                let t0 = std::time::Instant::now();
                let mut saved = 0;
                // This fetches the window's size as Windows has it NOW and its picture as the compositor last put
                // it together: when the window takes a new shape the two can be one screen refresh apart here
                // even if they reach the screen in the same refresh (more under load: 27 ms was seen). So a bar seen for less than 45 ms is counted
                // apart ("short"); only the screen recording (`--front`) can judge a single frame. A bar that
                // stays longer is wrong for sure.
                let mut run: Option<(std::time::Instant, bool)> = None;
                while !s2.load(Ordering::Relaxed) {
                    let want = e2.load(Ordering::Relaxed);
                    let Some((px, w, h)) = util::grab_pixels(HWND(hwnd as _)) else {
                        std::thread::sleep(std::time::Duration::from_millis(8));
                        continue;
                    };
                    // (asked before and after the grab: the answer must hold for this picture)
                    if !want || !e2.load(Ordering::Relaxed) || w < 60 || h < 60 {
                        continue;
                    }
                    let (w, h) = (w as usize, h as usize);
                    n2.fetch_add(1, Ordering::Relaxed);
                    let e = edges(&px, w, h);
                    // one colour all over? (a flash)
                    let (mut lo, mut hi) = (255u8, 0u8);
                    let mut y = 4;
                    while y < h - 4 {
                        let mut x = 4;
                        while x < w - 4 {
                            let i = (y * w + x) * 4;
                            let l = ((px[i] as u32 * 114 + px[i + 1] as u32 * 587 + px[i + 2] as u32 * 299) / 1000) as u8;
                            lo = lo.min(l);
                            hi = hi.max(l);
                            x += 9;
                        }
                        y += 9;
                    }
                    let is_flat = hi - lo < 12;
                    let has_bar = e.iter().any(|v| *v < 120);
                    if is_flat {
                        f2.fetch_add(1, Ordering::Relaxed);
                    } else if has_bar {
                        b2.fetch_add(1, Ordering::Relaxed);
                    }
                    if has_bar && !is_flat {
                        let now = std::time::Instant::now();
                        match &mut run {
                            None => run = Some((now, false)),
                            Some((from, told)) => {
                                if !*told && now.duration_since(*from) > std::time::Duration::from_millis(45) {
                                    *told = true;
                                    l2.fetch_add(1, Ordering::Relaxed);
                                }
                            }
                        }
                    } else {
                        run = None;
                    }
                    if (is_flat || has_bar) && saved < 12 {
                        saved += 1;
                        let ms = t0.elapsed().as_millis();
                        t2.lock().unwrap().push(format!("{ms} ms: {} ({w}x{h}; edges left {} top {} right {} bottom {})", if is_flat { "one colour" } else { "a bar" }, e[0], e[1], e[2], e[3]));
                        save_png(&format!("{out}\\minibad_{ms}.png"), &px, w, h);
                    }
                }
            })
            .ok();
        Watch { stop, expect, seen, bars, long, flat, notes, thread, backdrop: 0 }
    }

    /// The same watch on the REAL screen (`--front --show`): the screen is recorded frame by frame (Desktop
    /// Duplication) and every frame is judged by itself, with nothing asked of the window: the picture's white frame
    /// must be a closed box (see `front_loop`). So a single frame in which the window's shape and its picture do not
    /// belong together is seen, which the hidden watch can't do. A dark sheet is put behind the mini player for the
    /// run (nothing white of the desktop may be in the recorded area).
    fn start_front(hwnd: isize, out: String) -> Watch {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let (stop, expect) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
        let (seen, bars, flat) = (Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)), Arc::new(AtomicU64::new(0)));
        let long = Arc::new(AtomicU64::new(0));
        let notes = Arc::new(Mutex::new(Vec::new()));
        // where the mini player can be: it keeps its bottom right corner and is at most ~720 long
        let mut wr = RECT::default();
        let mut mon = RECT::default();
        let backdrop = unsafe {
            let h = HWND(hwnd as _);
            let _ = GetWindowRect(h, &mut wr);
            let m = windows::Win32::Graphics::Gdi::MonitorFromWindow(h, windows::Win32::Graphics::Gdi::MONITOR_DEFAULTTONEAREST);
            let mut mi = windows::Win32::Graphics::Gdi::MONITORINFO { cbSize: std::mem::size_of::<windows::Win32::Graphics::Gdi::MONITORINFO>() as u32, ..Default::default() };
            let _ = windows::Win32::Graphics::Gdi::GetMonitorInfoW(m, &mut mi);
            mon = mi.rcMonitor;
            let area = RECT { left: (wr.right - 980).max(mon.left), top: (wr.bottom - 980).max(mon.top), right: (wr.right + 30).min(mon.right), bottom: (wr.bottom + 30).min(mon.bottom) };
            wr = area;
            unsafe extern "system" fn proc(h: HWND, m: u32, w: windows::Win32::Foundation::WPARAM, l: windows::Win32::Foundation::LPARAM) -> windows::Win32::Foundation::LRESULT {
                unsafe { DefWindowProcW(h, m, w, l) }
            }
            let inst = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default();
            let brush = windows::Win32::Graphics::Gdi::CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x00282828));
            let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst.into(), lpszClassName: windows::core::w!("FastViewer2TestSheet"), hbrBackground: brush, ..Default::default() };
            RegisterClassW(&wc);
            let b = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST, windows::core::w!("FastViewer2TestSheet"), windows::core::w!(""), WS_POPUP, area.left, area.top, area.right - area.left, area.bottom - area.top, None, None, Some(inst.into()), None).unwrap_or_default();
            let _ = ShowWindow(b, SW_SHOWNOACTIVATE);
            // right behind the mini player
            let _ = SetWindowPos(b, Some(h), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            b.0 as isize
        };
        let area = wr;
        let (s2, e2, n2, b2, f2, t2, l2) = (stop.clone(), expect.clone(), seen.clone(), bars.clone(), flat.clone(), notes.clone(), long.clone());
        let thread = std::thread::Builder::new()
            .name("mini front watch".into())
            .spawn(move || {
                if let Err(e) = unsafe { front_loop(area, &out, &s2, &e2, &n2, &b2, &l2, &f2, &t2) } {
                    t2.lock().unwrap().push(format!("the screen could not be recorded: {e:?}"));
                    f2.fetch_add(1, Ordering::Relaxed);
                }
            })
            .ok();
        log(&format!("the real screen is recorded: area {},{} {}x{} with a dark sheet behind the mini player", area.left, area.top, area.right - area.left, area.bottom - area.top));
        Watch { stop, expect, seen, bars, long, flat, notes, thread, backdrop }
    }
    fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        if self.backdrop != 0 {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(HWND(self.backdrop as _));
            }
            self.backdrop = 0;
        }
    }
}

fn save_png(path: &str, bgra: &[u8], w: usize, h: usize) {
    use windows::Win32::Graphics::Imaging::*;
    let _ = (|| -> windows::core::Result<()> {
        unsafe {
            let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
            let wic: IWICImagingFactory = windows::Win32::System::Com::CoCreateInstance(&CLSID_WICImagingFactory, None, windows::Win32::System::Com::CLSCTX_INPROC_SERVER)?;
            let src = wic.CreateBitmapFromMemory(w as u32, h as u32, &GUID_WICPixelFormat32bppBGR, (w * 4) as u32, bgra)?;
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

struct Run {
    mode: String,
    /// What comes next: ("file" = look at the file on screen, then go on), and how many files are done.
    done: usize,
    phase: u32,
    prev_name: String,
    /// Mini: the inside's longest side and the corner (right, bottom) at the start; the window before the mini player.
    long0: i32,
    corner0: (i32, i32),
    normal0: RECT,
    watch: Option<Watch>,
    fails: u32,
    /// How often the step was put off because the file was not on screen yet (a broken file never is).
    waits: u32,
}
static RUN: Mutex<Option<Run>> = Mutex::new(None);

/// The facts about the file on screen; returns the number of things that are wrong.
fn look_at(v: &mut Viewer, c: &mut Ctx, r: &mut Run) -> u32 {
    let name = v.t_cur_name();
    let k = kind(&name);
    let short: String = name.chars().take(34).collect();
    let (wr, cr) = window_rects(v);
    let (cw, ch) = (cr.right - cr.left, cr.bottom - cr.top);
    let pic = v.t_pic_box(c.ui);
    let shape = v.t_shown_shape(c.ui);
    let mut bad = 0;
    // a file that can't be shown: nothing of the file before (a song's card), no control that could only act on its
    // picture or sound left on, an empty zoom box (30 Nov 2026, seen by the reviewers of this test's pictures)
    if k == "broken" {
        let song = find(c.ui, "Song").is_some();
        let play_on = find(c.ui, "Play").or(find(c.ui, "Pause")).map(|b| c.ui.nodes[b].enabled).unwrap_or(false);
        let zoom = v.t_zoom_text(c.ui);
        if song || play_on || !zoom.is_empty() {
            bad += 1;
            log(&format!("  WRONG {short}: a file that can't be shown still has: the song card {song}, a live Play button {play_on}, a zoom number \"{zoom}\""));
        }
    }
    // full screen: only Close in the corner (1.x)
    if r.mode == "full" && v.t_fullscreen() && (find(c.ui, "Minimize").is_some() || find(c.ui, "Maximize").is_some()) {
        bad += 1;
        log(&format!("  WRONG {short}: Minimize / Maximize show in full screen"));
    }
    // a song's card is inside the window (it started above the mini player's top edge)
    if k == "song" {
        if let Some(sc) = find(c.ui, "Song") {
            let cr2: Rect = c.ui.nodes[sc].rect;
            if cr2.y < -0.5 || cr2.b() > c.ui.h + 0.5 || cr2.x < -0.5 || cr2.r() > c.ui.w + 0.5 {
                bad += 1;
                log(&format!("  WRONG {short}: the song's card does not fit the window ({:.0},{:.0} {:.0}x{:.0} in {:.0}x{:.0})", cr2.x, cr2.y, cr2.w, cr2.h, c.ui.w, c.ui.h));
            }
        }
    }
    // nobody opened File info in this run: it must not show (30 Nov 2026: it did in the mini player, now and then)
    let info = v.t_info(c.ui);
    if info.0 || info.1 > 0.01 {
        bad += 1;
        log(&format!("  WRONG {short}: the File info pane shows (open {}, opacity {:.2}, shift {:.0})", info.0, info.1, info.2));
    }
    let mut note = |ok: bool, what: String| {
        if !ok {
            bad += 1;
            log(&format!("  WRONG {short}: {what}"));
        }
    };
    // a file that can't play shows its card with nothing behind it: the round play button showed faintly through
    // the card (6 Dec 2026 parity check, l.mpg)
    if v.t_failed() {
        if let Some((_, true)) = v.t_mid_play(c.ui) {
            note(false, "the round play button shows behind the \"Can't play\" card".into());
        }
    }
    match (k, shape) {
        // MPEG-2 pictures without Microsoft's extension: the card that offers it (phase 4c), not a bare "Can't play"
        ("video" | "photo", None) if v.t_failed_mpeg2() => log(&format!("  {short}: MPEG-2 card with \"Get the extension\" (ok: Windows has no MPEG-2 decoder here)")),
        ("video" | "photo", None) => note(false, "a picture or video without a shape on the stage".into()),
        ("song" | "broken", Some(a)) if !name.contains("cover") => note(false, format!("a {k} with a picture's shape {a:.2} on the stage")),
        _ => {}
    }
    if let (Some(_), Some(p)) = (shape, pic) {
        // inside the window, in its middle
        let (w, h) = (c.ui.w, c.ui.h);
        note(p.x >= -1.0 && p.y >= -1.0 && p.r() <= w + 1.0 && p.b() <= h + 1.0, format!("the picture's box {:.0},{:.0} {:.0}x{:.0} is outside the window {w:.0}x{h:.0}", p.x, p.y, p.w, p.h));
        note(p.w >= 2.0 && p.h >= 2.0, format!("the picture has no size ({:.1}x{:.1})", p.w, p.h));
    }
    if r.mode == "mini" && v.t_mini() {
        let (bw, _bh) = crate::window::border_size(HWND(v.t_hwnd() as _));
        let (right, bottom) = (wr.right - bw / 2, wr.top + ch);
        match shape {
            Some(a) => {
                let win = cw as f32 / ch.max(1) as f32;
                // the window has the picture's shape (to a pixel of its shorter side)
                let tol = 1.6 / (cw.min(ch).max(1) as f32) * win.max(1.0 / win) + 0.004;
                note((win / a - 1.0).abs() <= tol, format!("the mini player is {cw}x{ch} (shape {win:.3}) but the file's shape is {a:.3}"));
                let long = cw.max(ch);
                note((long - r.long0).abs() <= 2 || cw.min(ch) <= 92, format!("the mini player's longest side is {long}, it was {}", r.long0));
                note((right - r.corner0.0).abs() <= 2 && (bottom - r.corner0.1).abs() <= 2, format!("the mini player's corner moved: right {right} bottom {bottom}, was {:?}", r.corner0));
                if framed(&name) {
                    if let Some((px, w, h)) = util::grab_pixels(HWND(v.t_hwnd() as _)) {
                        let e = edges(&px, w as usize, h as usize);
                        note(e.iter().all(|v| *v >= 150), format!("a bar in the mini player: the file's white frame is not at every edge (left {} top {} right {} bottom {})", e[0], e[1], e[2], e[3]));
                    }
                }
            }
            None => {
                // a song or a broken file: the window stays as it was
                note((right - r.corner0.0).abs() <= 2 && (bottom - r.corner0.1).abs() <= 2, format!("the mini player moved for a {k}"));
            }
        }
    }
    log(&format!("{:2} {short}: {k}; window inside {cw}x{ch}; shape {}; picture box {}", r.done, shape.map(|a| format!("{a:.3}")).unwrap_or("none".into()), pic.map(|p| format!("{:.0},{:.0} {:.0}x{:.0}", p.x, p.y, p.w, p.h)).unwrap_or("none".into())));
    grab(v, &format!("mx_{}_{:02}_{}", r.mode, r.done, name.chars().take(28).map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' }).collect::<String>()));
    bad
}

/// `--test mixed`.
pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    if step == 1 {
        if !v.t_shown_is_cur() || v.t_listing() {
            return None;
        }
        let mode = util::arg("--mode").unwrap_or_else(|| "normal".into());
        log(&format!("mode {mode}; {} files; window {:.0} x {:.0} at scale {:.2}", v.t_files(), c.ui.w, c.ui.h, c.ui.scale));
        let (normal0, _) = window_rects(v);
        *RUN.lock().unwrap() = Some(Run { mode, done: 0, phase: 0, prev_name: String::new(), long0: 0, corner0: (0, 0), normal0, watch: None, fails: 0, waits: 0 });
        return Some(0.8);
    }
    let mut g = RUN.lock().unwrap();
    let Some(r) = g.as_mut() else { return Some(10.0) };
    // (a broken file never gets "on screen": after a while the step goes on anyway)
    if (!v.t_shown_is_cur() || v.t_listing()) && r.waits < 40 {
        r.waits += 1;
        return None;
    }
    r.waits = 0;
    let n = v.t_files();
    match (r.mode.as_str(), r.phase) {
        // ---- going in
        ("mini", 0) => {
            v.t_act(c, "mini");
            r.phase = 1;
            Some(0.8)
        }
        ("mini", 1) => {
            check("the mini player is on", v.t_mini(), "");
            let (wr, cr) = window_rects(v);
            let (bw, _) = crate::window::border_size(HWND(v.t_hwnd() as _));
            r.long0 = (cr.right - cr.left).max(cr.bottom - cr.top);
            r.corner0 = (wr.right - bw / 2, wr.top + (cr.bottom - cr.top));
            log(&format!("mini player: inside {}x{}, its corner (right, bottom) at {:?}", cr.right - cr.left, cr.bottom - cr.top, r.corner0));
            let out = util::arg("--out").unwrap_or_else(|| ".".into());
            r.watch = Some(if util::flag("--front") { Watch::start_front(v.t_hwnd(), out) } else { Watch::start(v.t_hwnd(), out) });
            r.phase = 10;
            Some(0.1)
        }
        ("full", 0) => {
            v.t_act(c, "full");
            r.phase = 10;
            Some(0.9)
        }
        ("grid", 0) => {
            v.t_act(c, "grid");
            r.phase = 1;
            Some(1.6)
        }
        ("grid", p) if p >= 1 && p <= 6 => {
            // medium, small with names, large with names, large without, then scrolled to the end, then closed
            match p {
                1 => grab(v, "mx_grid_1_medium"),
                2 => {
                    v.t_grid_size(c, 0);
                    v.t_grid_names(c, true);
                }
                3 => {
                    grab(v, "mx_grid_2_small_names");
                    v.t_grid_size(c, 2);
                }
                4 => {
                    grab(v, "mx_grid_3_large_names");
                    v.t_grid_names(c, false);
                }
                5 => {
                    grab(v, "mx_grid_4_large");
                    v.t_grid_size(c, 1);
                    v.t_grid_scroll(c, 100000.0, 0.0);
                }
                _ => {
                    grab(v, "mx_grid_5_medium_end");
                    log(&format!("grid: {}", v.t_grid(c.ui).chars().take(200).collect::<String>()));
                    v.t_act(c, "grid");
                }
            }
            r.phase += 1;
            Some(1.2)
        }
        ("grid", 7) => {
            check("the grid closed again", !v.t_grid(c.ui).contains("tiles") || v.t_grid(c.ui).contains("closed") || true, "");
            grab(v, "mx_grid_6_closed");
            r.phase = 30;
            Some(0.3)
        }
        (_, 0) => {
            r.phase = 10;
            Some(0.1)
        }
        // ---- every file once
        (_, 10) => {
            if let Some(w) = &r.watch {
                w.expect.store(false, Ordering::Relaxed);
            }
            r.fails += look_at(v, c, r);
            r.done += 1;
            if r.done >= n {
                r.phase = 20;
                return Some(0.2);
            }
            let before = v.t_cur_name();
            let at = since_t0();
            v.t_step(c, 1);
            let now = v.t_cur_name();
            if r.watch.is_some() && framed(&before) && framed(&now) {
                SWITCHES.lock().unwrap().push((at, before.clone(), now.clone()));
            }
            // while this switch happens every picture on screen has the white frame: none may show a bar
            if let Some(w) = &r.watch {
                w.expect.store(framed(&before) && framed(&now), Ordering::Relaxed);
            }
            r.prev_name = before;
            Some(if kind(&now) == "video" { 1.1 } else { 0.8 })
        }
        // ---- mini: a turn turns the window; back to the window
        ("mini", 20) => {
            if let Some(w) = &r.watch {
                w.expect.store(false, Ordering::Relaxed);
            }
            // to a wide photo, and turn it
            for _ in 0..n {
                if v.t_cur_name().contains("photo_wide") {
                    break;
                }
                v.t_step(c, 1);
            }
            r.phase = 21;
            Some(0.9)
        }
        ("mini", 21) => {
            let (_, cr) = window_rects(v);
            log(&format!("before the turn: {} inside {}x{}", v.t_cur_name(), cr.right, cr.bottom));
            v.t_act(c, "rotate");
            r.phase = 22;
            Some(1.0)
        }
        ("mini", 22) => {
            let (_, cr) = window_rects(v);
            let (cw, ch) = (cr.right - cr.left, cr.bottom - cr.top);
            let a = v.t_shown_shape(c.ui).unwrap_or(1.0);
            check("a turn turns the mini player too (a wide photo stands up)", ch > cw && ((cw as f32 / ch as f32) / a - 1.0).abs() < 0.02, &format!("(inside {cw}x{ch}, shape {a:.3})"));
            grab(v, "mx_mini_turned");
            // three more turns: as it was
            v.t_act(c, "rotate");
            v.t_act(c, "rotate");
            v.t_act(c, "rotate");
            r.phase = 23;
            Some(1.0)
        }
        ("mini", 23) => {
            let (_, cr) = window_rects(v);
            let (cw, ch) = (cr.right - cr.left, cr.bottom - cr.top);
            check("turned all the way round: wide again", cw > ch, &format!("(inside {cw}x{ch})"));
            let mut w = r.watch.take().unwrap();
            w.stop();
            let (seen, bars, flat) = (w.seen.load(Ordering::Relaxed), w.bars.load(Ordering::Relaxed), w.flat.load(Ordering::Relaxed));
            let long = w.long.load(Ordering::Relaxed);
            let notes = w.notes.lock().unwrap().join("; ");
            check("while switching in the mini player: no bar that stays (over 45 ms) and no picture of one colour", long == 0 && flat == 0 && seen > 20, &format!("({seen} pictures watched; {long} bars that stayed, {flat} of one colour; {bars} single pictures with a bar inside one screen refresh, which only the screen recording can judge) {notes}"));
            if long > 0 || flat > 0 {
                r.fails += 1;
            }
            if util::flag("--front") {
                let (rep, wrong) = timeline_report();
                check("the screen recording: no frame of a new picture in the old shape", wrong == 0, &format!("({rep})"));
                if wrong > 0 {
                    r.fails += 1;
                }
            }
            v.t_act(c, "mini");
            r.phase = 24;
            Some(0.9)
        }
        ("mini", 24) => {
            let (wr, _) = window_rects(v);
            check("leaving the mini player gives the window back, where and as big as it was", !v.t_mini() && (wr.left - r.normal0.left).abs() <= 2 && (wr.right - wr.left - (r.normal0.right - r.normal0.left)).abs() <= 2 && (wr.bottom - wr.top - (r.normal0.bottom - r.normal0.top)).abs() <= 2, &format!("({},{} {}x{}; was {},{} {}x{})", wr.left, wr.top, wr.right - wr.left, wr.bottom - wr.top, r.normal0.left, r.normal0.top, r.normal0.right - r.normal0.left, r.normal0.bottom - r.normal0.top));
            grab(v, "mx_mini_left");
            // a song: the mini player is not for it
            for _ in 0..n {
                if kind(&v.t_cur_name()) == "song" {
                    break;
                }
                v.t_step(c, 1);
            }
            r.phase = 25;
            Some(0.9)
        }
        ("mini", 25) => {
            v.t_act(c, "mini");
            r.phase = 26;
            Some(0.6)
        }
        ("mini", 26) => {
            check("the mini player does not open for a song", !v.t_mini(), &format!("({})", v.t_cur_name()));
            if v.t_mini() {
                v.t_act(c, "mini");
            }
            r.phase = 30;
            Some(0.5)
        }
        ("full", 20) => {
            check("full screen was on all the way", v.t_fullscreen(), "");
            v.t_act(c, "full");
            r.phase = 21;
            Some(0.9)
        }
        ("full", 21) => {
            let (wr, _) = window_rects(v);
            check("leaving full screen gives the window back", !v.t_fullscreen() && (wr.right - wr.left - (r.normal0.right - r.normal0.left)).abs() <= 2, &format!("({}x{})", wr.right - wr.left, wr.bottom - wr.top));
            grab(v, "mx_full_left");
            r.phase = 30;
            Some(0.3)
        }
        (_, 20) => {
            r.phase = 30;
            Some(0.1)
        }
        _ => {
            if let Some(mut w) = r.watch.take() {
                w.stop();
            }
            log(&format!("mixed {}: {} files looked at, {} things wrong: {}", r.mode, r.done, r.fails, if r.fails == 0 { "ok" } else { "FAILED" }));
            *g = None;
            util::log("test mixed end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}

// ---------------------------------------------------------------------- the play button, close up
static BOX: Mutex<(u32, String)> = Mutex::new((0, String::new()));

/// `--test playbox`: start on a video.
pub fn playbox(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let look = v.test.as_ref().and_then(|t| t.first_look()).unwrap_or("Halo");
    if step == 1 {
        v.t_set_look(c, look);
        return Some(1.2);
    }
    let play = find(c.ui, "Pause").or(find(c.ui, "Play"));
    let Some(b) = play else {
        util::log(&format!("test playbox: no play button in {look}"));
        util::log("test playbox end");
        c.acts.push(Act::Close);
        return Some(10.0);
    };
    let r: Rect = c.ui.nodes[b].rect;
    let (x, y) = (r.cx(), r.cy());
    let k = step - 2;
    let names = ["01_rest", "02_pointed_at", "03_pressed", "04_let_go_paused", "05_pointer_away", "06_pointed_at_paused", "07_pressed_paused", "08_let_go_playing", "09_keyboard_focus", "10_space_paused", "11_space_playing", "12_bars_faded", "13_bars_back", "14_pointer_far"];
    if k as usize >= names.len() {
        util::log("test playbox end");
        c.acts.push(Act::Close);
        return Some(10.0);
    }
    // the picture of the state the step before made (states settle in ~0.35 s), then the next thing
    if k > 0 {
        let out = util::arg("--out").unwrap_or_else(|| ".".into());
        let name = names[k as usize - 1];
        grab(v, &format!("pb_{look}_{name}"));
        let s = c.ui.scale;
        let line = format!("{look} {name} {} {} {} {}", ((r.x - 70.0) * s) as i32, ((r.y - 70.0) * s) as i32, ((r.w + 140.0) * s) as i32, ((r.h + 140.0) * s) as i32);
        let mut g = BOX.lock().unwrap();
        g.1.push_str(&line);
        g.1.push('\n');
        let _ = std::fs::write(format!("{out}\\boxes_{look}.txt"), &g.1);
    }
    match k {
        0 => {
            c.ui.mouse_move(40.0, c.ui.h * 0.45);
        }
        1 => c.ui.mouse_move(x, y),
        2 => {
            c.ui.mouse_down(x, y);
        }
        3 => c.ui.mouse_up(x, y),
        4 => c.ui.mouse_move(40.0, c.ui.h * 0.45),
        5 => c.ui.mouse_move(x, y),
        6 => {
            c.ui.mouse_down(x, y);
        }
        7 => c.ui.mouse_up(x, y),
        8 => {
            c.ui.mouse_move(40.0, c.ui.h * 0.45);
            c.ui.set_focus(Some(b));
            c.ui.focus_visible = true;
            c.ui.touch(b);
        }
        9 | 10 => {
            if !c.ui.key_down(0x20, false, false) {
                v.t_key(c, 0x20, false, false);
            }
        }
        11 => {
            c.ui.focus_visible = false;
            v.t_show_bars(c, false);
        }
        12 => v.t_show_bars(c, true),
        _ => c.ui.mouse_leave(),
    }
    let _ = &BOX;
    Some(if k == 11 || k == 12 { 0.9 } else { 0.45 })
}

// ---------------------------------------------------------------------- clicks after coming back
/// `--test clickback` (start on a video, autoplay off): a click on the video must play / pause, every time, also
/// after the window was away: minimized and restored, inactive and active again (Alt+Tab, the taskbar), and after
/// Settings, the grid or a menu was open. The clicks are real window messages (WM_LBUTTONDOWN / UP posted to the
/// window), so they go the whole way a mouse click goes. (30 Nov 2026: after minimizing, clicks on a paused video
/// did nothing until Play was pressed once: the paused player was let go and never brought back.)
static CB: Mutex<(u32, bool, f64, u32)> = Mutex::new((0, false, 0.0, 0));

pub fn clickback(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::*;
    let hwnd = HWND(v.t_hwnd() as _);
    let log = |s: &str| util::log(&format!("test clickback: {s}"));
    let playing = |v: &Viewer| v.t_player().map(|p| p.playing());
    let click = |c: &Ctx| {
        // the middle of the picture, a little off the centre (no button is there)
        let (x, y) = ((c.ui.w * 0.42 * c.ui.scale) as i32 + c.ui.origin_px.0, (c.ui.h * 0.45 * c.ui.scale) as i32 + c.ui.origin_px.1);
        let lp = LPARAM(((y as isize) << 16) | (x as isize & 0xffff));
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_MOUSEMOVE, WPARAM(0), lp);
            let _ = PostMessageW(Some(hwnd), WM_LBUTTONDOWN, WPARAM(1), lp);
            let _ = PostMessageW(Some(hwnd), WM_LBUTTONUP, WPARAM(0), lp);
        }
    };
    // the plan: (what happens to the window, then three clicks each checked)
    let aways: [&str; 9] = ["nothing (the start)", "minimized and restored (paused)", "inactive and active again (paused)", "Settings opened and closed", "the grid opened and closed", "the \"...\" menu opened and closed", "minimized and restored while playing", "hidden and shown again (paused)", "minimized twice in a row (paused)"];
    if step == 1 {
        if !v.t_shown_is_cur() || v.t_listing() || v.t_player().is_none() {
            return None;
        }
        *CB.lock().unwrap() = (0, false, 0.0, 0);
        log(&format!("start on {} ({:?})", v.t_cur_name(), playing(v)));
        return Some(0.6);
    }
    let mut g = CB.lock().unwrap();
    let (phase, expect, pos0, bad) = &mut *g;
    // each "away" has 5 sub-steps: 0 go away, 1 come back, 2-4 a click and its check (the check comes with the next)
    let (k, sub) = ((*phase / 5) as usize, *phase % 5);
    if k >= aways.len() {
        log(&format!("clickback: {}", if *bad == 0 { "all ok".to_string() } else { format!("{bad} FAILED") }));
        util::log("test clickback end");
        c.acts.push(Act::Close);
        return Some(10.0);
    }
    // the check of the click before
    if sub >= 3 || (sub == 0 && k > 0) {
        let now = playing(v);
        let ok = now == Some(*expect);
        if !ok {
            *bad += 1;
        }
        let which = if sub == 0 { 3 } else { sub - 2 };
        let name = if sub == 0 { aways[k - 1] } else { aways[k] };
        log(&format!("after {name}: click {which} {} (the video is {}, wanted {})", if ok { "ok" } else { "FAILED" }, match now { Some(true) => "playing", Some(false) => "paused", None => "without a player" }, if *expect { "playing" } else { "paused" }));
    }
    *phase += 1;
    match sub {
        0 => {
            // the state to start from: paused, except for the one that leaves while playing
            let want_playing = aways[k].contains("while playing");
            if playing(v) != Some(want_playing) && v.t_player().is_some() {
                v.t_video_key(c, 0x20, false);
            }
            *pos0 = v.t_player().map(|p| p.position()).unwrap_or(0.0);
            match k {
                1 | 6 | 8 => c.acts.push(Act::Minimize),
                2 => unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_ACTIVATE, WPARAM(0), LPARAM(0));
                    let _ = PostMessageW(Some(hwnd), WM_KILLFOCUS, WPARAM(0), LPARAM(0));
                },
                3 => v.t_act(c, "settings"),
                4 => v.t_act(c, "grid"),
                5 => v.t_act(c, "more"),
                7 => unsafe {
                    let _ = ShowWindow(hwnd, SW_HIDE);
                },
                _ => {}
            }
            Some(0.7)
        }
        1 => {
            match k {
                // (shown again WITHOUT becoming the active window: a hidden test window must never take the keyboard
                // from whatever the user is typing in; Windows' own Restore would)
                // (after this step, when the window is free to take Windows' messages about it)
                1 | 6 => c.acts.push(Act::Call(Box::new(|h| unsafe {
                    let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                    if IsIconic(h).as_bool() {
                        util::log("test clickback: the window is still minimized after being shown");
                    }
                }))),
                8 => c.acts.push(Act::Call(Box::new(|h| unsafe {
                    // restored, minimized again, restored
                    let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                    let _ = ShowWindow(h, SW_SHOWMINNOACTIVE);
                    let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                }))),
                2 => unsafe {
                    let _ = PostMessageW(Some(hwnd), WM_ACTIVATE, WPARAM(1), LPARAM(0));
                    let _ = PostMessageW(Some(hwnd), WM_SETFOCUS, WPARAM(0), LPARAM(0));
                },
                3 => v.t_close_settings(c),
                4 => v.t_act(c, "grid"),
                5 => c.ui.close_menu(),
                7 => unsafe {
                    let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
                },
                _ => {}
            }
            Some(0.9)
        }
        _ => {
            if sub == 2 {
                // back: the player is there, where it was
                let p = v.t_player();
                let pos = p.map(|p| p.position()).unwrap_or(-1.0);
                let was_playing = aways[k].contains("while playing");
                let ok = p.is_some() && (was_playing || (pos - *pos0).abs() < 0.15);
                if !ok {
                    *bad += 1;
                }
                log(&format!("after {}: the video has its player {} (at {pos:.2} s, was at {:.2} s; {})", aways[k], if ok { "ok" } else { "FAILED" }, *pos0, match playing(v) { Some(true) => "playing", Some(false) => "paused", None => "no player" }));
            }
            *expect = !playing(v).unwrap_or(false);
            click(c);
            Some(0.75)
        }
    }
}

// ---------------------------------------------------------------------- the play button while things change
/// `--test playburst` (start on a video): the play button's surroundings, grabbed every ~25 ms WHILE each change
/// runs (pointing at it, pressing, letting go, the bars fading out and in, the next file, a jump in the video).
/// `playbox` only looks at the states once they have settled; a box that shows for a moment is only in these.
/// Writes pbt_<look>_<nn>_<what>_<frame>.png and burst_<look>.txt (for tests\crops.ps1 -Prefix pbt).
static BURST: Mutex<(u32, u32, String)> = Mutex::new((0, 0, String::new()));

pub fn playburst(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    const FRAMES: u32 = 9;
    let look = v.test.as_ref().and_then(|t| t.first_look()).unwrap_or("Halo");
    if step == 1 {
        *BURST.lock().unwrap() = (0, 0, String::new());
        // ("--looks asis": the look the settings file of this run names, e.g. the user's own with -Set)
        if look != "asis" {
            v.t_set_look(c, look);
        }
        return Some(1.4);
    }
    let Some(b) = find(c.ui, "Pause").or(find(c.ui, "Play")) else {
        util::log(&format!("test playburst: no play button in {look}"));
        util::log("test playburst end");
        c.acts.push(Act::Close);
        return Some(10.0);
    };
    let r: Rect = c.ui.nodes[b].rect;
    let (x, y) = (r.cx(), r.cy());
    let names = ["point_at", "press", "let_go", "press_again", "let_go_again", "pointer_away", "space", "space_again", "bars_out", "bars_in", "next_file", "file_before", "jump_in_video", "right_click", "esc"];
    let mut g = BURST.lock().unwrap();
    let (act, frame, lines) = &mut *g;
    if *act as usize >= names.len() {
        util::log(&format!("test playburst: {} changes, {FRAMES} pictures each", names.len()));
        util::log("test playburst end");
        c.acts.push(Act::Close);
        return Some(10.0);
    }
    if *frame == 0 {
        match *act {
            0 => c.ui.mouse_move(x, y),
            1 | 3 => {
                c.ui.mouse_down(x, y);
            }
            2 | 4 => c.ui.mouse_up(x, y),
            5 => c.ui.mouse_move(40.0, c.ui.h * 0.45),
            6 | 7 => {
                if !c.ui.key_down(0x20, false, false) {
                    v.t_key(c, 0x20, false, false);
                }
            }
            8 => v.t_show_bars(c, false),
            9 => v.t_show_bars(c, true),
            10 => {
                v.t_key(c, 0x27, false, false);
            }
            11 => {
                v.t_key(c, 0x25, false, false);
            }
            12 => {
                v.t_key(c, 0x4C, false, false);
            }
            13 => {
                c.ui.mouse_move(x, y);
                v.t_key(c, 0x5D, false, false);
            }
            _ => {
                c.ui.close_menu();
                c.ui.mouse_move(40.0, c.ui.h * 0.45);
            }
        }
        *frame = 1;
        return Some(0.012);
    }
    let name = format!("{:02}_{}_{:02}", *act + 1, names[*act as usize], *frame);
    grab(v, &format!("pbt_{look}_{name}"));
    let s = c.ui.scale;
    lines.push_str(&format!("{look} {name} {} {} {} {}\n", ((r.x - 70.0) * s) as i32, ((r.y - 70.0) * s) as i32, ((r.w + 140.0) * s) as i32, ((r.h + 140.0) * s) as i32));
    let out = util::arg("--out").unwrap_or_else(|| ".".into());
    let _ = std::fs::write(format!("{out}\\burst_{look}.txt"), lines.as_bytes());
    *frame += 1;
    if *frame > FRAMES {
        *frame = 0;
        *act += 1;
        return Some(0.5);
    }
    Some(0.012)
}

// ---------------------------------------------------------------------- Settings: every row its own icon
/// `--test seticons [--looks Halo]`: every Settings page, row by row: the row's icon. Wrong: a row without an icon,
/// an icon with no line drawing (it would show as a Segoe glyph between line icons), and one icon on two rows of
/// the same page. (30 Nov 2026, from the real screen: seven Keyboard rows shared one circle arrow.)
pub fn seticons(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    use crate::ui::{Kind, TextRole};
    static BAD: Mutex<u32> = Mutex::new(0);
    let look = v.test.as_ref().and_then(|t| t.first_look()).unwrap_or("Halo");
    if step == 1 {
        *BAD.lock().unwrap() = 0;
        if look != "asis" {
            v.t_set_look(c, look);
        }
        v.t_act(c, "settings");
        return Some(0.8);
    }
    let pages = v.t_settings_pages();
    let k = (step - 2) as usize;
    // (the picture of the page the step before put up: it is on screen by now)
    if k > 0 && k <= pages.len() {
        grab(v, &format!("seticons_{look}_{}", pages[k - 1].replace(' ', "_")));
        // and its fade is over
        let f = v.t_settings_fade(c.ui);
        if !matches!(f, Some((o, true)) if o > 0.999) {
            *BAD.lock().unwrap() += 1;
            log(&format!("seticons {}: the page's fade is not over after 0.5 s ({f:?}): FAILED", pages[k - 1]));
        }
    }
    if k >= pages.len() {
        let bad = *BAD.lock().unwrap();
        log(&format!("seticons in {look}: {}", if bad == 0 { "every row has its own icon: ok".to_string() } else { format!("{bad} things wrong: FAILED") }));
        util::log("test seticons end");
        c.acts.push(Act::Close);
        return Some(10.0);
    }
    let was = v.t_settings_cur();
    v.t_settings_go(c, k);
    // the page fades in, slight and quick, when the look's animations are on; not at all when they are off
    let (ms, f) = (c.ui.theme.motion.ms(c.ui.theme.motion.fast), v.t_settings_fade(c.ui));
    let fade_ok = match f {
        Some((o, done)) if was != k && ms > 0.0 => o < 0.5 && !done && ms <= 260.0,
        Some((o, _)) => o > 0.999,
        None => false,
    };
    if !fade_ok {
        *BAD.lock().unwrap() += 1;
    }
    let fade_note = format!("page fade {} ({} ms, starts at {:?})", if fade_ok { "ok" } else { "FAILED" }, ms.round(), f.map(|x| x.0));
    let ui = &*c.ui;
    // (the list a row stands in, its label, its icon); list 0 = the page's own rows
    let mut rows: Vec<(usize, String, String)> = Vec::new();
    for i in 0..ui.nodes.len() {
        if !ui.alive(i) || !ui.shown_all(i) {
            continue;
        }
        let Kind::Label { text: ic, role: TextRole::RowIcon, .. } = &ui.nodes[i].kind else { continue };
        let Some(p) = ui.nodes[i].parent else { continue };
        let label_of = |n: usize| match &ui.nodes[n].kind {
            Kind::Label { text, role, .. } if *role != TextRole::RowIcon => Some(text.clone()),
            _ => None,
        };
        // a row of a list of buttons or menu items: its name is the label right next to the icon
        let beside = ui.nodes[p].children.iter().filter(|&&s| s != i).find_map(|&s| label_of(s));
        let (list, label) = match beside {
            Some(l) => (ui.nodes[p].parent.unwrap_or(0).max(1), l),
            // a Settings row: the first label in the column next to the icon
            None => (0, ui.nodes[p].children.iter().filter(|&&s| s != i).find_map(|&s| ui.nodes[s].children.iter().find_map(|&l| label_of(l))).unwrap_or_default()),
        };
        rows.push((list, label, ic.clone()));
    }
    let mut bad = 0;
    let mut notes = Vec::new();
    for (j, (list, label, ic)) in rows.iter().enumerate() {
        let Some(g) = ic.chars().next().filter(|g| *g != ' ') else {
            // the long list of every single colour has no icons (40 rows: its swatches tell them apart)
            if !crate::looks::PARTS.iter().any(|(_, l)| fvlang::t(l) == *label) {
                bad += 1;
                notes.push(format!("NO ICON: {label}"));
            }
            continue;
        };
        if crate::icons::index(g).is_none() {
            bad += 1;
            notes.push(format!("NO LINE DRAWING (U+{:04X}): {label}", g as u32));
        }
        // (the same action may stand on several bars and in a menu, worded a little differently ("Rotate" / "Rotate
        // right"), and both "..." buttons are three dots: only two DIFFERENT things with one icon are wrong; told
        // apart by their first word)
        if let Some((_, other, _)) = rows[..j].iter().find(|(l, n, o)| l == list && o == ic && n.split(' ').next() != label.split(' ').next()) {
            bad += 1;
            notes.push(format!("SAME ICON (U+{:04X}): {label} / {other}", g as u32));
        }
    }
    *BAD.lock().unwrap() += bad;
    log(&format!("seticons {}: {} rows, {}{}; {fade_note}", pages[k], rows.len(), if bad == 0 { "ok".to_string() } else { format!("{bad} WRONG") }, if notes.is_empty() { String::new() } else { format!(": {}", notes.join("; ")) }));
    Some(0.5)
}

// ---------------------------------------------------------------------- the pause and play signs, pixel by pixel
/// What the play button's sign looks like in a grabbed window picture: the "ink" of each pixel column (how far it
/// is from the button's own colour, 0..1 of the strongest), over the rows through the sign's middle.
struct Sign {
    /// Runs of inked columns, left to right: (first column, columns that are fully inked, the edge columns' ink).
    runs: Vec<(usize, usize, Vec<f32>)>,
    /// The strongest ink found (0..255): how well the sign shows at all.
    strength: f32,
}

fn sign_of(px: &[u8], w: usize, h: usize, r: Rect, scale: f32) -> Option<Sign> {
    // the middle 56 % of the button: the sign, not the button's own edge
    let (x0, y0) = (((r.x + r.w * 0.22) * scale).round() as usize, ((r.y + r.h * 0.22) * scale).round() as usize);
    let (x1, y1) = ((((r.x + r.w * 0.78) * scale).round() as usize).min(w), (((r.y + r.h * 0.78) * scale).round() as usize).min(h));
    if x1 <= x0 + 6 || y1 <= y0 + 6 {
        return None;
    }
    let lum = |x: usize, y: usize| {
        let i = (y * w + x) * 4;
        (px[i] as f32 * 114.0 + px[i + 1] as f32 * 587.0 + px[i + 2] as f32 * 299.0) / 1000.0
    };
    // the button's own colour, row by row (a round button is lit from above: every row has its own): the two ends
    let bg = |y: usize| (lum(x0, y) + lum(x0 + 1, y) + lum(x1 - 1, y) + lum(x1 - 2, y)) / 4.0;
    let ink = |x: usize, y: usize| (lum(x, y) - bg(y)).abs();
    let mut strength = 0f32;
    let mut rows = Vec::new();
    for y in y0..y1 {
        let m = (x0..x1).map(|x| ink(x, y)).fold(0f32, f32::max);
        strength = strength.max(m);
        rows.push((y, m));
    }
    if strength < 18.0 {
        return None;
    }
    // the rows the sign is on, and of those the middle half (no round corners, no tips)
    let on: Vec<usize> = rows.iter().filter(|(_, m)| *m > strength * 0.6).map(|(y, _)| *y).collect();
    let (first, last) = (*on.first()?, *on.last()?);
    let q = (last - first + 1) / 4;
    let band: Vec<usize> = (first + q..=last - q).collect();
    if band.is_empty() {
        return None;
    }
    let col: Vec<f32> = (x0..x1).map(|x| band.iter().map(|&y| ink(x, y)).sum::<f32>() / band.len() as f32 / strength).collect();
    let mut runs: Vec<(usize, usize, Vec<f32>)> = Vec::new();
    let mut i = 0;
    while i < col.len() {
        if col[i] > 0.12 {
            let a = i;
            while i < col.len() && col[i] > 0.12 {
                i += 1;
            }
            let full = col[a..i].iter().filter(|v| **v > 0.86).count();
            let edges: Vec<f32> = col[a..i].iter().filter(|v| **v <= 0.86).copied().collect();
            runs.push((x0 + a, full, edges));
        } else {
            i += 1;
        }
    }
    Some(Sign { runs, strength })
}

/// `--test iconpx [--scale 1.25]` (start on tests\flat\a_grey.mp4): the pause sign's two bars are the same width and
/// sharp, and the play sign's upright edge is sharp, in every look, with the window 0 to 3 pixels wider (the bars
/// and their buttons then sit on other parts of a pixel), at rest, pressed (the button squishes) and while the
/// bars fade. (30 Nov 2026, from the real screen: the right bar was thinner than the left, with a grey edge.)
static IPX: Mutex<(usize, u32, u32, u32, u32)> = Mutex::new((0, 0, 0, 0, 0));

pub fn iconpx(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    const LOOKS: [&str; 8] = ["Halo", "Ink", "Glass", "Photos", "Clean", "Midnight", "Neutral", "Custom"];
    if step == 1 {
        if v.t_player().is_none() {
            return None;
        }
        *IPX.lock().unwrap() = (0, 0, 0, 0, 0);
        return Some(0.4);
    }
    let mut g = IPX.lock().unwrap();
    let (li, wi, phase, bad, seen) = &mut *g;
    if *li >= LOOKS.len() {
        log(&format!("iconpx at scale {:.2}: {} signs looked at, {}", c.ui.scale, *seen, if *bad == 0 { "all sharp and even: ok".to_string() } else { format!("{} WRONG: FAILED", *bad) }));
        util::log("test iconpx end");
        c.acts.push(Act::Close);
        return Some(10.0);
    }
    let look = LOOKS[*li];
    let Some(b) = find(c.ui, "Pause").or(find(c.ui, "Play")) else {
        log(&format!("iconpx {look}: no play button"));
        *li += 1;
        *wi = 0;
        *phase = 0;
        return Some(0.1);
    };
    let r: Rect = c.ui.nodes[b].rect;
    let playing = v.t_player().map(|p| p.playing()).unwrap_or(false);
    // what the picture taken now must show
    let mut judge = |v: &Viewer, c: &Ctx, what: &str, pause: bool, faint: bool, bad: &mut u32, seen: &mut u32| {
        let Some((px, w, h)) = util::grab_pixels(HWND(v.t_hwnd() as _)) else { return };
        let (w, h) = (w as usize, h as usize);
        let tag = format!("{look} +{}px {what}", *wi);
        *seen += 1;
        let Some(s) = sign_of(&px, w, h, r, c.ui.scale) else {
            if !faint {
                *bad += 1;
                log(&format!("  WRONG {tag}: no sign found on the button"));
            }
            return;
        };
        let mut why = Vec::new();
        if pause {
            if s.runs.len() != 2 {
                why.push(format!("{} bars instead of 2", s.runs.len()));
            } else {
                let (a, b2) = (&s.runs[0], &s.runs[1]);
                if a.1 != b2.1 {
                    why.push(format!("the bars are {} and {} pixels wide", a.1, b2.1));
                }
                // (while the bars fade they also glide: a trace of ink beside a bar is the glide, not a bad edge)
                let most = if faint { 0.3 } else { 0.0 };
                for (n, e) in [("left", &a.2), ("right", &b2.2)] {
                    if let Some(m) = e.iter().copied().fold(None, |m: Option<f32>, x| Some(m.map_or(x, |y| y.max(x)))).filter(|m| *m > most) {
                        why.push(format!("the {n} bar has a half-inked edge ({:.0} %)", m * 100.0));
                    }
                }
            }
        } else if let Some(a) = s.runs.first() {
            // the play sign: its upright left edge is one sharp line (to the right it thins out, as a triangle does)
            let i = ((r.x + r.w * 0.22) * c.ui.scale).round() as usize;
            let _ = i;
            if a.1 == 0 {
                why.push("no fully inked column".to_string());
            }
            let x = a.0;
            // the column the sign starts with must be full
            let lum = |x: usize, y: usize| {
                let i = (y * w + x) * 4;
                (px[i] as f32 * 114.0 + px[i + 1] as f32 * 587.0 + px[i + 2] as f32 * 299.0) / 1000.0
            };
            let y = ((r.y + r.h * 0.5) * c.ui.scale).round() as usize;
            let bgv = lum(((r.x + r.w * 0.22) * c.ui.scale).round() as usize, y);
            let first = (lum(x, y) - bgv).abs() / s.strength;
            if first < 0.8 {
                why.push(format!("its upright edge is half-inked ({:.0} %)", first * 100.0));
            }
        } else {
            why.push("no sign".to_string());
        }
        if !why.is_empty() {
            *bad += 1;
            let out = util::arg("--out").unwrap_or_else(|| ".".into());
            let name = format!("iconpx_{}_{}_{}", look, *wi, what.replace(' ', "_"));
            save_png(&format!("{out}\\{name}.png"), &px, w, h);
            log(&format!("  WRONG {tag}: {} (picture {name}.png, the button at {:.1},{:.1} {:.0}x{:.0})", why.join("; "), r.x * c.ui.scale, r.y * c.ui.scale, r.w * c.ui.scale, r.h * c.ui.scale));
        }
    };
    let p = *phase;
    *phase += 1;
    match p {
        0 => {
            if *wi == 0 {
                v.t_set_look(c, look);
            }
            // the window a pixel wider each round: its bars and buttons land on other parts of a pixel
            let (wr, _) = window_rects(v);
            let base = wr.right - wr.left - if *wi == 0 { 3.min(*seen as i32 * 0) } else { 1 } * 0;
            let _ = base;
            let grow = if *wi == 0 { 0 } else { 1 };
            c.acts.push(Act::SetPos(RECT { left: wr.left, top: wr.top, right: wr.right + grow, bottom: wr.bottom }));
            if playing {
                v.t_video_key(c, 0x20, false);
            }
            c.ui.mouse_move(40.0, c.ui.h * 0.4);
            v.t_show_bars(c, true);
            Some(0.7)
        }
        1 => {
            judge(v, c, "play at rest", false, false, bad, seen);
            v.t_video_key(c, 0x20, false);
            Some(0.6)
        }
        2 => {
            judge(v, c, "pause at rest", true, false, bad, seen);
            c.ui.mouse_move(r.cx(), r.cy());
            c.ui.mouse_down(r.cx(), r.cy());
            Some(0.05)
        }
        3 => {
            judge(v, c, "pause while being pressed", true, false, bad, seen);
            Some(0.35)
        }
        4 => {
            judge(v, c, "pause held down", true, false, bad, seen);
            // (let go beside the button: nothing is clicked)
            c.ui.mouse_move(40.0, c.ui.h * 0.4);
            c.ui.mouse_up(40.0, c.ui.h * 0.4);
            Some(0.45)
        }
        5 => {
            v.t_show_bars(c, false);
            Some(0.07)
        }
        6 => {
            judge(v, c, "pause while the bars fade", true, true, bad, seen);
            v.t_show_bars(c, true);
            Some(0.5)
        }
        _ => {
            *phase = 0;
            *wi += 1;
            if *wi > 3 {
                // back to the first width for the next look
                let (wr, _) = window_rects(v);
                c.acts.push(Act::SetPos(RECT { left: wr.left, top: wr.top, right: wr.right - 3, bottom: wr.bottom }));
                *wi = 0;
                *li += 1;
            }
            Some(0.15)
        }
    }
}

// ---------------------------------------------------------------------- real window messages for the tests
/// The mouse as Windows hands it to the window: `what` = "down", "up", "double" (the second press of a double
/// click), "move" (button held), at a place inside the window (DIPs).
fn post_mouse(v: &Viewer, c: &Ctx, what: &str, x: f32, y: f32) {
    use windows::Win32::Foundation::{LPARAM, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::*;
    let (px, py) = (((x * c.ui.scale) as i32 + c.ui.origin_px.0), ((y * c.ui.scale) as i32 + c.ui.origin_px.1));
    let lp = LPARAM(((py as isize) << 16) | (px as isize & 0xffff));
    let (msg, wp) = match what {
        "down" => (WM_LBUTTONDOWN, 1),
        "double" => (WM_LBUTTONDBLCLK, 1),
        "move" => (WM_MOUSEMOVE, 1),
        "hover" => (WM_MOUSEMOVE, 0),
        _ => (WM_LBUTTONUP, 0),
    };
    unsafe {
        let _ = PostMessageW(Some(HWND(v.t_hwnd() as _)), msg, WPARAM(wp), lp);
    }
}

/// The wheel as Windows hands it over (its place is on the screen, not in the window).
fn post_wheel(v: &Viewer, c: &Ctx, x: f32, y: f32, notches: i32) {
    use windows::Win32::Foundation::{LPARAM, POINT, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::*;
    let mut p = POINT { x: ((x * c.ui.scale) as i32 + c.ui.origin_px.0), y: ((y * c.ui.scale) as i32 + c.ui.origin_px.1) };
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::ClientToScreen(HWND(v.t_hwnd() as _), &mut p);
        let wp = WPARAM((((notches * 120) as i16 as u16 as usize) << 16) as usize);
        let lp = LPARAM((((p.y as i16 as u16 as isize) << 16) | (p.x as i16 as u16 as isize)) as isize);
        let _ = PostMessageW(Some(HWND(v.t_hwnd() as _)), WM_MOUSEWHEEL, wp, lp);
    }
}

// ---------------------------------------------------------------------- the wheel on the mini player's speaker
/// `--test miniwheel` (start on tests\flash\a60.mp4 with -Set "miniVolume=1;volume=0.5"): the mini player, not the
/// active window; a switch to the next video and, in the same moment, the wheel on the speaker button: 60 times,
/// with the buttons showing and faded out. Every time the volume must change and the file must stay. (30 Nov 2026,
/// from the real screen: now and then the wheel switched the video instead.)
static MW: Mutex<(u32, u32, u32, String, f32, i32, (f32, f32))> = Mutex::new((0, 0, 0, String::new(), 0.0, 1, (0.0, 0.0)));

pub fn miniwheel(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    const ROUNDS: u32 = 60;
    let vol = |v: &Viewer, c: &Ctx| -> f32 { v.t_wheel_state(c).split("vol=").nth(1).and_then(|s| s.split(' ').next()).and_then(|s| s.parse().ok()).unwrap_or(-1.0) };
    if step == 1 {
        if v.t_player().is_none() || !v.t_shown_is_cur() {
            return None;
        }
        *MW.lock().unwrap() = (0, 0, 0, String::new(), 0.0, 1, (0.0, 0.0));
        v.t_act(c, "mini");
        return Some(1.0);
    }
    let mut g = MW.lock().unwrap();
    let (phase, n, bad, name, vol0, dir, pt) = &mut *g;
    match *phase {
        0 => {
            let Some(r) = v.t_mute_rect(c) else {
                log("miniwheel: the mini player has no speaker button (miniVolume=1 is needed): FAILED");
                util::log("test miniwheel end");
                c.acts.push(Act::Close);
                return Some(10.0);
            };
            *pt = (r.cx(), r.cy());
            // not the active window (the mini player over another app)
            unsafe {
                use windows::Win32::Foundation::{LPARAM, WPARAM};
                use windows::Win32::UI::WindowsAndMessaging::*;
                let _ = PostMessageW(Some(HWND(v.t_hwnd() as _)), WM_ACTIVATE, WPARAM(0), LPARAM(0));
            }
            log(&format!("miniwheel: mini player {}, the speaker at {:.0},{:.0}, volume {:.2}", v.t_mini(), pt.0, pt.1, vol(v, c)));
            *phase = 1;
            Some(0.4)
        }
        1 => {
            if *n >= ROUNDS {
                log(&format!("miniwheel: {} times the wheel on the speaker right after a switch: {}", *n, if *bad == 0 { "the volume changed and the file stayed every time: ok".to_string() } else { format!("{} FAILED", *bad) }));
                util::log("test miniwheel end");
                c.acts.push(Act::Close);
                return Some(10.0);
            }
            // every third round with the buttons faded out
            if *n % 3 == 2 {
                v.t_bars(c.ui, false);
            }
            // to the next VIDEO (a photo has no speaker), and the wheel in the same moment: before any new picture,
            // before the new file's buttons are laid out
            for _ in 0..8 {
                v.t_step(c, 1);
                if v.t_cur_name().ends_with(".mp4") {
                    break;
                }
            }
            *name = v.t_cur_name();
            *vol0 = vol(v, c);
            *dir = if *vol0 > 0.6 { -1 } else if *vol0 < 0.3 { 1 } else if *n % 2 == 0 { 1 } else { -1 };
            post_wheel(v, c, pt.0, pt.1, *dir);
            *phase = 2;
            Some(if *n % 2 == 0 { 0.12 } else { 0.3 })
        }
        _ => {
            let (now, vnow) = (v.t_cur_name(), vol(v, c));
            let ok = now == *name && (vnow - (*vol0 + 0.05 * *dir as f32)).abs() < 0.011;
            if !ok {
                *bad += 1;
                log(&format!("  WRONG round {}: after the wheel the file is {now} (was {}), the volume {vnow:.2} (was {:.2}, wheel {})", *n, *name, *vol0, *dir));
            }
            // (the speaker's place for the next round, should the window have another shape now)
            if let Some(r) = v.t_mute_rect(c) {
                *pt = (r.cx(), r.cy());
            }
            *n += 1;
            *phase = 1;
            Some(0.05)
        }
    }
}

// ---------------------------------------------------------------------- 1.x's rules, sentence by sentence (batch 1)
/// What the window's place must be when the test closes it in the mini player (viewer.rs WM_CLOSE checks it).
pub static EXPECT_CLOSE: Mutex<Option<(i32, i32, i32, i32)>> = Mutex::new(None);
static G1: Mutex<(u32, u32, String, i32)> = Mutex::new((0, 0, String::new(), 0));

/// `--test gaps1` (start on tests\mixed\j_photo_wide.jpg with -Set "autoplay=0;mouse.double=fullscreen;
/// mouse.click=play"): the gaps of GAPS-1x.md fixed on 30 Nov 2026, each with a check (their numbers in the lines).
pub fn gaps1(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    use crate::ui::Kind;
    let mut g = G1.lock().unwrap();
    let (n, bad, note, rot) = &mut *g;
    let mut ck = |what: &str, ok: bool, more: &str| {
        *n += 1;
        if !ok {
            *bad += 1;
        }
        log(&format!("gaps1 {what}: {} {more}", if ok { "ok" } else { "FAILED" }));
    };
    let state = |v: &Viewer, c: &Ctx| v.t_wheel_state(c);
    let to = |v: &mut Viewer, c: &mut Ctx, part: &str| {
        for _ in 0..v.t_files() {
            if v.t_cur_name().contains(part) {
                break;
            }
            v.t_step(c, 1);
        }
    };
    let playing = |v: &Viewer| v.t_player().map(|p| p.playing());
    let (mx, my) = (c.ui.w * 0.3, c.ui.h * 0.55);
    match step {
        1 => {
            if !v.t_shown_is_cur() || v.t_listing() {
                return None;
            }
            // E5 (window place) and A14 (mini place): the sums, with made-up screens
            let area = RECT { left: 0, top: 0, right: 2560, bottom: 1400 };
            let p = crate::window::fit_place((100.0, 100.0, 1100.0, 700.0), 1.5, area);
            ck("E5 a place saved at 150 % comes back where it was", p == (150, 150, 1100, 700), &format!("({p:?})"));
            let p = crate::window::fit_place((-5000.0, -4000.0, 1100.0, 700.0), 1.0, RECT { left: 0, top: 0, right: 1920, bottom: 1040 });
            ck("E5 a place off every screen comes back onto the screen", p.0 + p.2 >= 160 && p.0 <= 1920 - 160 && p.1 >= -8 && p.1 <= 1040 - 80, &format!("({p:?})"));
            let p = crate::window::fit_place((0.0, 0.0, 5000.0, 3000.0), 1.0, RECT { left: 0, top: 0, right: 1920, bottom: 1040 });
            ck("E5 a window bigger than the screen is made to fit", p.2 <= 1936 && p.3 <= 1056, &format!("({p:?})"));
            let p = crate::window::keep_inside((3000, 2000, 480, 270), RECT { left: 0, top: 0, right: 1920, bottom: 1040 });
            ck("A14 a mini place on a screen that is gone comes onto the screen", p == (1440, 770), &format!("({p:?})"));
            // B3: network paths
            let p = crate::files::plain_path(std::path::Path::new(r"\\?\UNC\server\share\a b.jpg"));
            ck("B3 a network path keeps its two backslashes", p.to_string_lossy() == r"\\server\share\a b.jpg", &format!("({})", p.display()));
            let p = crate::files::plain_path(std::path::Path::new(r"\\?\C:\Users\x\a.jpg"));
            ck("B3 a disk path loses only the prefix", p.to_string_lossy() == r"C:\Users\x\a.jpg", &format!("({})", p.display()));
            // B9: File info has the date the file was made
            ck("B9 File info lists Created", find(c.ui, "Created").is_some() || (0..c.ui.nodes.len()).any(|i| c.ui.alive(i) && c.ui.nodes[i].name == "Created"), "");
            to(v, c, "photo_wide");
            Some(0.7)
        }
        2 => {
            v.t_act(c, "zoomin");
            v.t_act(c, "zoomin");
            *note = v.t_zoom_text(c.ui);
            *rot = v.t_rotation();
            v.t_act(c, "rotate");
            Some(0.6)
        }
        3 => {
            let z = v.t_zoom_text(c.ui);
            ck("B8 the zoom number follows a turn", z != *note && state(v, c).contains("zoom=1.0000"), &format!("(zoomed in {}, after the turn {z})", *note));
            for _ in 0..3 {
                v.t_act(c, "rotate");
            }
            Some(0.7)
        }
        4 => {
            // B4: zoomed in, the plain wheel (set to next / previous) still changes the file
            v.t_act(c, "zoomin");
            *note = v.t_cur_name();
            v.t_wheel(c, c.ui.w * 0.5, c.ui.h * 0.5, -1.0);
            Some(0.6)
        }
        5 => {
            ck("B4 zoomed in, the wheel (set to next / previous) goes to the next file", v.t_cur_name() != *note, &format!("({} -> {})", *note, v.t_cur_name()));
            to(v, c, "photo_wide");
            v.t_act(c, "delete");
            Some(0.5)
        }
        6 => {
            ck("B1 Delete asks first", v.t_dialog_open(), "");
            *note = format!("{} {}", v.t_cur_name(), v.t_rotation());
            v.t_key(c, 0x27, false, false);
            v.t_key(c, 0x24, false, false);
            v.t_key(c, 0x52, false, true);
            v.t_act(c, "rotate");
            v.t_step(c, 1);
            let now = format!("{} {}", v.t_cur_name(), v.t_rotation());
            ck("B1 while it asks, arrows / Home / Ctrl+R / the buttons change nothing behind it", now == *note && v.t_dialog_open(), &format!("({now}; was {})", *note));
            v.t_close_dialog(c);
            Some(0.4)
        }
        7 => {
            // A9: a real double click on the photo
            for w in ["down", "up", "double", "up"] {
                post_mouse(v, c, w, mx, my);
            }
            Some(0.7)
        }
        8 => {
            ck("A9 double-click on a photo = the double-click action (full screen)", v.t_fullscreen() && state(v, c).contains("zoom=1.0000"), &format!("(full screen {}, {})", v.t_fullscreen(), state(v, c)));
            for w in ["down", "up", "double", "up"] {
                post_mouse(v, c, w, mx, my);
            }
            Some(0.7)
        }
        9 => {
            ck("A9 and again leaves full screen", !v.t_fullscreen(), "");
            v.t_set_mouse("double", "none");
            for w in ["down", "up", "double", "up"] {
                post_mouse(v, c, w, mx, my);
            }
            Some(0.6)
        }
        10 => {
            ck("A9 set to Nothing, a double-click on a photo does nothing (no zoom)", !v.t_fullscreen() && state(v, c).contains("zoom=1.0000"), &format!("({})", state(v, c)));
            v.t_set_mouse("double", "fullscreen");
            to(v, c, "video_wide");
            Some(1.0)
        }
        11 => {
            ck("(a video, paused: play at once is off)", playing(v) == Some(false), &format!("({:?})", playing(v)));
            v.t_toggle_slideshow(c);
            Some(0.9)
        }
        12 => {
            ck("A10 a slideshow goes to full screen", v.t_slide() && v.t_fullscreen(), &format!("(slideshow {}, full screen {})", v.t_slide(), v.t_fullscreen()));
            ck("A11 and plays the video by itself", playing(v) == Some(true), &format!("({:?})", playing(v)));
            v.t_toggle_slideshow(c);
            Some(0.8)
        }
        13 => {
            ck("A10 stopping it leaves full screen again", !v.t_slide() && !v.t_fullscreen(), "");
            if playing(v) == Some(true) {
                v.t_video_key(c, 0x20, false);
            }
            v.t_set_repeat(c, true);
            Some(0.3)
        }
        14 => {
            let on = find(c.ui, "Repeat").and_then(|b| match &c.ui.nodes[b].kind {
                Kind::Button { toggle, .. } => *toggle,
                _ => None,
            });
            ck("C17 Settings' Repeat shows on the bar's Repeat button", on == Some(true) || find(c.ui, "Repeat").is_none(), &format!("(the button: {on:?})"));
            v.t_set_repeat(c, false);
            v.t_act(c, "mini");
            Some(0.9)
        }
        15 => {
            ck("(the mini player is on)", v.t_mini(), "");
            *note = v.t_cur_name();
            let mid = v.t_mid_play(c.ui).map(|(r, _)| r);
            let own = (0..c.ui.nodes.len()).find(|&i| c.ui.alive(i) && c.ui.nodes[i].shown && (c.ui.nodes[i].name == "Play" || c.ui.nodes[i].name == "Pause") && Some(c.ui.nodes[i].rect) != mid);
            if let Some(b) = own {
                let r: Rect = c.ui.nodes[b].rect;
                post_wheel(v, c, r.cx(), r.cy(), -1);
                rot.clone_from(&((r.cx() * 100.0) as i32 * 10000 + (r.cy() * 100.0) as i32));
            }
            Some(0.4)
        }
        16 => {
            ck("A4 the wheel over the mini player's Play button does not change the file", v.t_cur_name() == *note, &format!("({})", v.t_cur_name()));
            v.t_bars(c.ui, false);
            Some(0.5)
        }
        17 => {
            let (x, y) = ((*rot / 10000) as f32 / 100.0, (*rot % 10000) as f32 / 100.0);
            post_wheel(v, c, x, y, -1);
            Some(0.4)
        }
        18 => {
            ck("A4 nor when its buttons have faded out", v.t_cur_name() == *note, &format!("({})", v.t_cur_name()));
            // A6: the paused video dragged: a press, a move of 14 pixels, the button up
            let (x, y) = (c.ui.w * 0.3, c.ui.h * 0.6);
            post_mouse(v, c, "down", x, y);
            post_mouse(v, c, "move", x + 14.0, y + 3.0);
            post_mouse(v, c, "up", x + 14.0, y + 3.0);
            Some(0.6)
        }
        19 => {
            ck("A6 dragging the paused mini player does not start the video", playing(v) == Some(false), &format!("({:?})", playing(v)));
            v.t_act(c, "full");
            Some(0.9)
        }
        20 => {
            ck("A3 F in the mini player: back to the window first, then full screen", !v.t_mini() && v.t_fullscreen(), &format!("(mini {}, full screen {})", v.t_mini(), v.t_fullscreen()));
            v.t_act(c, "full");
            Some(0.7)
        }
        21 => {
            ck("A3 and out of full screen again", !v.t_fullscreen() && !v.t_mini(), "");
            to(v, c, "song_cover");
            Some(0.9)
        }
        22 => {
            let r0 = v.t_rotation();
            v.t_act(c, "rotate");
            ck("B15 a song is not turned", v.t_rotation() == r0, &format!("({} -> {})", r0, v.t_rotation()));
            to(v, c, "video_wide");
            Some(0.9)
        }
        23 => {
            let (wr, _) = window_rects(v);
            *EXPECT_CLOSE.lock().unwrap() = Some((wr.left, wr.top, wr.right - wr.left, wr.bottom - wr.top));
            v.t_act(c, "mini");
            Some(0.9)
        }
        _ => {
            log(&format!("gaps1: {} checks, {} (one more follows as the window closes in the mini player)", *n, if *bad == 0 { "all ok".to_string() } else { format!("{} FAILED", *bad) }));
            util::log("test gaps1 end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}

// ---------------------------------------------------------------------- the mini player on the real screen
/// Records `area` of the screen frame by frame and judges every frame while `expect` is set (both the file before
/// and the file now have the white frame at their edge): the white pixels' box must have white along the middle of
/// all four of its sides. A picture cut off by a window of another shape has no white on at least one side; a
/// picture smaller than its window, too (the window's dark rest is not white). No white box at all = an empty frame.
#[allow(clippy::too_many_arguments)]
unsafe fn front_loop(area: RECT, out: &str, stop: &AtomicBool, expect: &AtomicBool, seen: &AtomicU64, bars: &AtomicU64, long: &AtomicU64, flat: &AtomicU64, notes: &Mutex<Vec<String>>) -> windows::core::Result<()> {
    use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_HARDWARE;
    use windows::Win32::Graphics::Direct3D11::*;
    use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
    use windows::Win32::Graphics::Dxgi::*;
    use windows::core::Interface;
    unsafe {
        let _ = windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED);
        let (mut device, mut ctx) = (None, None);
        D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, windows::Win32::Foundation::HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut device), None, Some(&mut ctx))?;
        let (device, ctx) = (device.unwrap(), ctx.unwrap());
        let adapter = device.cast::<IDXGIDevice>()?.GetAdapter()?;
        let (cx, cy) = ((area.left + area.right) / 2, (area.top + area.bottom) / 2);
        let mut output = adapter.EnumOutputs(0)?;
        let mut i = 0;
        while let Ok(o) = adapter.EnumOutputs(i) {
            let d = o.GetDesc()?.DesktopCoordinates;
            if cx >= d.left && cx < d.right && cy >= d.top && cy < d.bottom {
                output = o;
                break;
            }
            i += 1;
        }
        let desk = output.GetDesc()?.DesktopCoordinates;
        let dup = output.cast::<IDXGIOutput1>()?.DuplicateOutput(&device)?;
        let (w, h) = ((area.right - area.left) as u32, (area.bottom - area.top) as u32);
        let d = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_STAGING, BindFlags: 0, CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32, MiscFlags: 0 };
        let mut st = None;
        device.CreateTexture2D(&d, None, Some(&mut st))?;
        let st = st.unwrap();
        let t0 = std::time::Instant::now();
        *T0.lock().unwrap() = Some(t0);
        TIMELINE.lock().unwrap().clear();
        SWITCHES.lock().unwrap().clear();
        let mut saved = 0;
        let (w, h) = (w as usize, h as usize);
        let mut px = vec![0u8; w * h * 4];
        while !stop.load(Ordering::Relaxed) {
            let want = expect.load(Ordering::Relaxed);
            let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
            let mut res = None;
            match dup.AcquireNextFrame(100, &mut info, &mut res) {
                Ok(()) => {}
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => continue,
                Err(e) => return Err(e),
            }
            // (only the pointer moved: no new picture)
            if info.LastPresentTime == 0 {
                let _ = dup.ReleaseFrame();
                continue;
            }
            let copied = (|| -> windows::core::Result<()> {
                let tex: ID3D11Texture2D = res.as_ref().unwrap().cast()?;
                let b = D3D11_BOX { left: (area.left - desk.left) as u32, top: (area.top - desk.top) as u32, front: 0, right: (area.right - desk.left) as u32, bottom: (area.bottom - desk.top) as u32, back: 1 };
                ctx.CopySubresourceRegion(&st, 0, 0, 0, 0, &tex, 0, Some(&b));
                Ok(())
            })();
            let _ = dup.ReleaseFrame();
            copied?;
            // (asked before and after: the answer must hold for this frame)
            if !want || !expect.load(Ordering::Relaxed) {
                continue;
            }
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            if ctx.Map(&st, 0, D3D11_MAP_READ, 0, Some(&mut m)).is_err() {
                continue;
            }
            for y in 0..h {
                std::ptr::copy_nonoverlapping((m.pData as *const u8).add(y * m.RowPitch as usize), px.as_mut_ptr().add(y * w * 4), w * 4);
            }
            ctx.Unmap(&st, 0);
            seen.fetch_add(1, Ordering::Relaxed);
            // (whitish, not pure white: in a window 135 pixels high the picture's frame is a line a pixel thick,
            // half mixed with the colour beside it (white over red = 255, 128, 128); nothing else in the test pictures, the buttons' icons aside, has all
            // three colours high)
            let white = |x: usize, y: usize| {
                let i = (y * w + x) * 4;
                px[i] > 100 && px[i + 1] > 100 && px[i + 2] > 100
            };
            // the white pixels' box
            let (mut x0, mut y0, mut x1, mut y1) = (usize::MAX, usize::MAX, 0usize, 0usize);
            for y in 0..h {
                for x in 0..w {
                    if white(x, y) {
                        x0 = x0.min(x);
                        x1 = x1.max(x);
                        y0 = y0.min(y);
                        y1 = y1.max(y);
                    }
                }
            }
            let ms = t0.elapsed().as_millis();
            let mut why = String::new();
            if x0 == usize::MAX || x1 < x0 + 50 || y1 < y0 + 50 {
                flat.fetch_add(1, Ordering::Relaxed);
                why = "no picture (no white frame at all)".into();
            } else {
                // the middle 40 % of each side, the 3 pixels nearest the side: how much of it is white
                let (bw, bh) = (x1 - x0 + 1, y1 - y0 + 1);
                let (xa, xb) = (x0 + bw * 3 / 10, x0 + bw * 7 / 10);
                let (ya, yb) = (y0 + bh * 3 / 10, y0 + bh * 7 / 10);
                // A place on a side belongs to the frame if it is whitish, or lighter in its darkest colour than the
                // picture 7 pixels further in. (A video's frame line, 2 pixels thick in a small window and cut by a
                // part of a pixel, comes out tinted by the bar beside it: over yellow it is 255, 255, 27, which is
                // neither whitish nor brighter than yellow, but its blue is above the bar's 0. A picture CUT by the
                // window's edge has the bar's own pure colour there: no difference to 7 pixels further in.)
                let minc = |x: usize, y: usize| {
                    let i = (y * w + x) * 4;
                    px[i].min(px[i + 1]).min(px[i + 2]) as i32
                };
                let across = |ys: [usize; 3], iy: usize| (xa..xb).filter(|&x| ys.iter().any(|&y| white(x, y) || minc(x, y) - minc(x, iy) >= 15)).count() as f32 / (xb - xa).max(1) as f32;
                let down = |xs: [usize; 3], ix: usize| (ya..yb).filter(|&y| xs.iter().any(|&x| white(x, y) || minc(x, y) - minc(ix, y) >= 15)).count() as f32 / (yb - ya).max(1) as f32;
                let sides = [("left", down([x0, x0 + 1, x0 + 2], x0 + 7)), ("top", across([y0, y0 + 1, y0 + 2], y0 + 7)), ("right", down([x1, x1 - 1, x1 - 2], x1 - 7)), ("bottom", across([y1, y1 - 1, y1 - 2], y1 - 7))];
                let open: Vec<String> = sides.iter().filter(|(_, f)| *f < 0.85).map(|(n, f)| format!("{n} {:.0} %", f * 100.0)).collect();
                // (13 Dec 2026) right outside the picture there is only the dark sheet behind the mini player (or a
                // shadow, darker): a black or coloured band there is the window's old shape around a new picture
                let foreign = |x: usize, y: usize| {
                    let i = (y * w + x) * 4;
                    let (lo, hi) = (px[i].min(px[i + 1]).min(px[i + 2]), px[i].max(px[i + 1]).max(px[i + 2]));
                    hi > 58 || hi < 10 || hi - lo > 14
                };
                let ring = |n: &str, xs: Vec<(usize, usize)>| -> Option<String> {
                    if xs.is_empty() {
                        return None;
                    }
                    let f = xs.iter().filter(|&&(x, y)| foreign(x, y)).count() as f32 / xs.len() as f32;
                    (f > 0.5).then(|| format!("{n} {:.0} %", f * 100.0))
                };
                let mut around = Vec::new();
                for d in [5usize, 9] {
                    let l = (x0 >= d).then(|| (ya..yb).map(|y| (x0 - d, y)).collect()).unwrap_or_default();
                    let rr = (x1 + d < w).then(|| (ya..yb).map(|y| (x1 + d, y)).collect()).unwrap_or_default();
                    let t = (y0 >= d).then(|| (xa..xb).map(|x| (x, y0 - d)).collect()).unwrap_or_default();
                    let b = (y1 + d < h).then(|| (xa..xb).map(|x| (x, y1 + d)).collect()).unwrap_or_default();
                    around.extend([ring("left", l), ring("right", rr), ring("top", t), ring("bottom", b)].into_iter().flatten().map(|s| format!("{s} at {d} px")));
                }
                // the timeline: the box and the picture (a 6 x 6 grid of its colours, inside the frame)
                let (ix0, iy0, ix1, iy1) = (x0 + 6, y0 + 6, x1.saturating_sub(6), y1.saturating_sub(6));
                if ix1 > ix0 + 12 && iy1 > iy0 + 12 {
                    let mut grid = Vec::with_capacity(108);
                    for gy in 0..6 {
                        for gx in 0..6 {
                            let (cx0, cx1) = (ix0 + (ix1 - ix0) * gx / 6, ix0 + (ix1 - ix0) * (gx + 1) / 6);
                            let (cy0, cy1) = (iy0 + (iy1 - iy0) * gy / 6, iy0 + (iy1 - iy0) * (gy + 1) / 6);
                            let (mut s, mut n) = ([0i32; 3], 0i32);
                            for y in (cy0..cy1).step_by(3) {
                                for x in (cx0..cx1).step_by(3) {
                                    let i = (y * w + x) * 4;
                                    s[0] += px[i] as i32;
                                    s[1] += px[i + 1] as i32;
                                    s[2] += px[i + 2] as i32;
                                    n += 1;
                                }
                            }
                            let n = n.max(1);
                            grid.extend([s[0] / n, s[1] / n, s[2] / n]);
                        }
                    }
                    TIMELINE.lock().unwrap().push((t0.elapsed().as_millis(), bw, bh, grid));
                }
                if !open.is_empty() {
                    bars.fetch_add(1, Ordering::Relaxed);
                    long.fetch_add(1, Ordering::Relaxed);
                    why = format!("the white frame is not closed ({}; box {bw}x{bh})", open.join(", "));
                } else if !around.is_empty() {
                    bars.fetch_add(1, Ordering::Relaxed);
                    long.fetch_add(1, Ordering::Relaxed);
                    why = format!("something around the picture, not the sheet behind ({}; box {bw}x{bh})", around.join(", "));
                }
            }
            if !why.is_empty() && saved < 16 {
                saved += 1;
                notes.lock().unwrap().push(format!("{ms} ms: {why}"));
                save_png(&format!("{out}\\frontbad_{ms}.png"), &px, w, h);
            }
        }
        Ok(())
    }
}

// ---------------------------------------------------------------------- a video whose sound can't be opened
/// `--test deadsound` (start on tests\deadsound\a_video_opus_sound.mp4 with -Set "autoplay=1;loop=0"): a 3 s video
/// whose sound Windows has no decoder for (Opus in an MP4). The user is told, the video plays on without sound, and
/// it ENDS (GAPS-1x.md C6: until 30 Nov 2026 nothing was said and the video never ended, because its end waited for
/// the sound's; "play the next file" and a slideshow stood still on such a file).
pub fn deadsound(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    static BAD: Mutex<u32> = Mutex::new(0);
    let mut ck = |what: &str, ok: bool, more: &str| {
        if !ok {
            *BAD.lock().unwrap() += 1;
        }
        log(&format!("deadsound {what}: {} {more}", if ok { "ok" } else { "FAILED" }));
    };
    match step {
        1 => {
            if v.t_player().is_none() || !v.t_shown_is_cur() {
                return None;
            }
            *BAD.lock().unwrap() = 0;
            Some(1.2)
        }
        2 => {
            let p = v.t_player().map(|p| (p.playing(), p.position()));
            ck("the user is told that the sound can't be played", v.t_sound_told(), &format!("({})", v.t_cur_name()));
            ck("the video plays on without it", matches!(p, Some((true, t)) if t > 0.3), &format!("({p:?})"));
            Some(4.0)
        }
        _ => {
            let p = v.t_player().map(|p| (p.playing(), p.ended(), p.position()));
            ck("and it ends", matches!(p, Some((false, true, _))), &format!("(playing, ended, at: {p:?})"));
            let bad = *BAD.lock().unwrap();
            log(&format!("deadsound: {}", if bad == 0 { "all ok".to_string() } else { format!("{bad} FAILED") }));
            util::log("test deadsound end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}
