// Phase 4b tests (1 Dec 2026 on). Hidden and silent like every `--test`.
//
// `--test glasslive` (-File glass\a_redblue.mp4 -Set "autoplay=1;glass=100"): the frosted glass of the bottom
// middle pill over a PLAYING video must follow the video at once (report: behind the bottom middle control pill
// the frosted glass lagged while a video played). The clip turns red and blue every 0.25 s. The window's own picture
// is grabbed ~100 times; each time the pill's colour (red minus blue, inside the pill) must lean the same way as the
// video just above it, at the latest in the next grab. `--snapshot-glass` brings back the old way (a blurred
// snapshot every 0.25 s) to show the test sees it. Then 4 s without grabs: the process's processor time while playing
// with the bars shown.
use crate::ui::{Fill, Kind};
use crate::util::{self, Rect};
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use windows::Win32::Foundation::HWND;

static BAD: AtomicU32 = AtomicU32::new(0);
static N: AtomicU32 = AtomicU32::new(0);
static AGREE: AtomicU32 = AtomicU32::new(0);
static COUNTED: AtomicU32 = AtomicU32::new(0);
static FROST: AtomicU64 = AtomicU64::new(0);
static CYC: AtomicU64 = AtomicU64::new(0);
static RUN: AtomicU32 = AtomicU32::new(0);
static LONGEST: AtomicU32 = AtomicU32::new(0);
static T0: AtomicU64 = AtomicU64::new(0);

fn log(s: &str) {
    util::log(&format!("test glasslive: {s}"));
}

/// The bottom middle glass pill: the widest shown glass panel whose middle lies in the bottom third, middle third.
pub fn pill(c: &Ctx) -> Option<Rect> {
    let ui = &c.ui;
    let mut best: Option<Rect> = None;
    for i in 0..ui.nodes.len() {
        if !ui.alive(i) || !ui.nodes[i].shown {
            continue;
        }
        if let Kind::Panel { fill: Fill::Glass | Fill::GlassBar(_), .. } = ui.nodes[i].kind {
            let r = ui.nodes[i].rect;
            let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
            if r.w > 40.0 && cy > ui.h * 0.66 && cx > ui.w * 0.33 && cx < ui.w * 0.67 && best.map(|b| r.w > b.w).unwrap_or(true) {
                best = Some(r);
            }
        }
    }
    best
}

/// Mean (red - blue) of a box of the grabbed picture (DIPs), and whether the box held pixels.
fn rb(px: &[u8], w: usize, h: usize, s: f32, r: Rect) -> f32 {
    let (x0, y0) = ((r.x * s).max(0.0) as usize, (r.y * s).max(0.0) as usize);
    let (x1, y1) = (((r.x + r.w) * s) as usize, ((r.y + r.h) * s) as usize);
    let (mut sum, mut n) = (0f32, 0f32);
    for y in y0..y1.min(h) {
        for x in x0..x1.min(w) {
            let i = (y * w + x) * 4;
            sum += px[i + 2] as f32 - px[i] as f32;
            n += 1.0;
        }
    }
    sum / n.max(1.0)
}

pub fn glasslive(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    const GRABS: u32 = 100;
    match step {
        1 => {
            BAD.store(0, Ordering::Relaxed);
            log(&format!("live glass: {}", crate::gfx::LIVE_GLASS.load(Ordering::Relaxed)));
            v.t_bars(&mut c.ui, true);
            Some(1.5)
        }
        2..=101 => {
            let Some(p) = pill(c) else {
                if step == 2 {
                    log("no glass pill at the bottom middle: FAILED");
                    BAD.fetch_add(1, Ordering::Relaxed);
                }
                return Some(0.03);
            };
            let Some((px, w, h)) = util::grab_pixels(HWND(v.t_hwnd() as _)) else { return Some(0.03) };
            let s = c.ui.scale;
            // inside the pill, away from its rounded ends; the video just above it (above the dim's edge too)
            let inside = Rect::new(p.x + p.h * 0.6, p.y + p.h * 0.2, (p.w - p.h * 1.2).max(4.0), p.h * 0.6);
            let above = Rect::new(p.x + p.w * 0.25, (p.y - 60.0).max(0.0), p.w * 0.5, 30.0);
            let (gp, gv) = (rb(&px, w as usize, h as usize, s, inside), rb(&px, w as usize, h as usize, s, above));
            N.fetch_add(1, Ordering::Relaxed);
            // only clear moments count (a grab during the change of colour is neither)
            if gv.abs() > 120.0 {
                COUNTED.fetch_add(1, Ordering::Relaxed);
                FROST.fetch_add(gp.abs() as u64, Ordering::Relaxed);
                if gp.signum() == gv.signum() && gp.abs() > 6.0 {
                    AGREE.fetch_add(1, Ordering::Relaxed);
                    RUN.store(0, Ordering::Relaxed);
                } else {
                    let r = RUN.fetch_add(1, Ordering::Relaxed) + 1;
                    LONGEST.fetch_max(r, Ordering::Relaxed);
                    let below = Rect::new(p.x + p.w * 0.25, p.y + 4.0, p.w * 0.5, 6.0);
                    log(&format!("grab {step} at {:.3} s: pill {gp:.0}, video above {gv:.0}, pill's top edge {:.0}", crate::anim::clock(), rb(&px, w as usize, h as usize, s, below)));
                }
            }
            if step == 2 || step == 50 {
                let out = util::arg("--out").unwrap_or_else(|| ".".into());
                util::grab_window(HWND(v.t_hwnd() as _), &format!("{out}\\glasslive_{step}.png"));
                log(&format!("pill {:.0},{:.0} {:.0}x{:.0}; pill red-blue {gp:.0}, video above {gv:.0}", p.x, p.y, p.w, p.h));
            }
            Some(0.031)
        }
        102 => {
            let (n, k, a) = (N.load(Ordering::Relaxed), COUNTED.load(Ordering::Relaxed), AGREE.load(Ordering::Relaxed));
            let frost = FROST.load(Ordering::Relaxed) as f32 / k.max(1) as f32;
            // the pill may show the colour before for ONE grab after a change (grabs are ~40 ms apart; the real
            // screen's lag in screen frames is measured by tests\visible-glass.sh), never for two in a row
            let longest = LONGEST.load(Ordering::Relaxed);
            log(&format!("longest run of grabs where the pill still showed the colour before: {longest}"));
            let ok = k >= GRABS / 3 && longest <= 1 && a * 100 >= k * 70;
            if !ok {
                BAD.fetch_add(1, Ordering::Relaxed);
            }
            log(&format!("{n} grabs, {k} at a clear colour: the pill showed the video's colour in {a} ({:.0} %), mean pill colour {frost:.0}: {}", a as f32 * 100.0 / k.max(1) as f32, if ok { "ok" } else { "FAILED" }));
            T0.store((crate::anim::clock() * 1e6) as u64, Ordering::Relaxed);
            CYC.store(util::cycles(), Ordering::Relaxed);
            Some(4.0)
        }
        103 => {
            let secs = crate::anim::clock() - T0.load(Ordering::Relaxed) as f64 / 1e6;
            let cyc = (util::cycles() - CYC.load(Ordering::Relaxed)) as f64;
            log(&format!("playing with the bars shown: {:.2} % of one core over {secs:.1} s (cycles at the base clock)", cyc / 3.7e9 / secs * 100.0));
            Some(0.1)
        }
        _ => {
            let n = BAD.load(Ordering::Relaxed);
            log(&format!("glasslive: {}", if n == 0 { "ok".to_string() } else { format!("{n} FAILED") }));
            util::log("test glasslive end");
            c.acts.push(Act::Close);
            let _ = v;
            Some(10.0)
        }
    }
}

// ------------------------------------------------------------------------------------------ the last 11 GAPS rows
// `--test gaps2` (tests\gaps2.ps1: a scratch copy of tests\gaps2 = three photos, a video, a song, a Medal clip with
// three tracks; --test-bin stands in for the Recycle Bin): A7 small viewing area, A12 fade through, B18 a deleted
// photo fades away, B23 the folder listed again off the window's thread, B24 the pointer brings the neighbours back,
// C7 Sound volumes, C13 loop seams, C14 following the default speakers, C15 the stats box, C16 skip without a length,
// E9 docked bars.
static G_BAD: AtomicU32 = AtomicU32::new(0);
static G_N: AtomicU64 = AtomicU64::new(0);
static G_POS: AtomicU64 = AtomicU64::new(0);
fn glog(s: &str) {
    util::log(&format!("test gaps2: {s}"));
}
fn gchk(what: &str, ok: bool, d: &str) {
    if !ok {
        G_BAD.fetch_add(1, Ordering::Relaxed);
    }
    glog(&format!("{what}: {} {d}", if ok { "ok" } else { "FAILED" }));
}
fn set_size(c: &mut Ctx, w: i32, h: i32) {
    c.acts.push(Act::Call(Box::new(move |hw| unsafe {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let _ = SetWindowPos(hw, None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    })));
}

pub fn gaps2(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    use crate::viewer::skip_target;
    match step {
        1 => {
            // C16: the skip rule (a player whose length isn't known can't be made on purpose: the rule is checked)
            gchk("C16 forward skip, length unknown: nothing", skip_target(3.0, 10.0, 0.0, false).is_none(), "");
            gchk("C16 back skip, length unknown: goes back", skip_target(3.0, -10.0, 0.0, false) == Some(0.0), "");
            gchk("C16 known length: stops 0.25 s before the end / Repeat wraps", skip_target(55.0, 10.0, 60.0, false) == Some(59.75) && skip_target(55.0, 10.0, 60.0, true) == Some(5.0), "");
            // C13: seam fades: every sample still there, the cut ends near 0 and the start ramps up over two pieces
            let mut a = vec![1.0f32; 2 * 1000];
            crate::sound::seam_out(&mut a);
            let mut b1 = vec![1.0f32; 2 * 50];
            let mut b2 = vec![1.0f32; 2 * 200];
            let left = crate::sound::seam_in(&mut b1, crate::sound::SEAM);
            let left2 = crate::sound::seam_in(&mut b2, left);
            let ramp_ok = b1.windows(2).all(|w| w[1] >= w[0] - 1e-6) && b2[0] > b1[2 * 49] && left2 == 0 && b2[2 * 70] > 0.99;
            gchk("C13 loop seam: the old loop's end fades out over 2.5 ms, the new one fades in", a[0] == 1.0 && a[a.len() - 1] < 0.01 && a.iter().all(|x| *x > 0.0) && b1[0] < 0.01 && ramp_ok, &format!("(end {:.3}, start {:.3})", a[a.len() - 1], b1[0]));
            // C7: soundVol= read as 1.x writes it
            let s = crate::settings::Settings::parse("soundVol=150,50\r\n");
            gchk("C7 soundVol= read", s.sound_vol == vec![150, 50], &format!("{:?}", s.sound_vol));
            // A7: a normal window, then a small one
            let (small, arrow, _) = v.t_small(&c.ui);
            gchk("A7 a normal window: full-size arrows", !small && arrow >= 40.0, &format!("(arrow {arrow})"));
            set_size(c, 520, 320);
            Some(0.8)
        }
        2 => {
            let (small, arrow, _) = v.t_small(&c.ui);
            gchk("A7 under 560 x 330: arrows 0.7 as big (rebuilt on the way)", small && arrow > 25.0 && arrow < 34.0, &format!("(small {small}, arrow {arrow}, window {} x {})", c.ui.w, c.ui.h));
            set_size(c, 1100, 700);
            Some(0.8)
        }
        3 => {
            let (small, arrow, _) = v.t_small(&c.ui);
            gchk("A7 back to a big window: arrows full size", !small && arrow >= 40.0, &format!("(arrow {arrow})"));
            // E9: Photos docks its bars: the picture lies between them
            v.t_set_look(c, "Photos");
            Some(0.6)
        }
        4 => {
            let r = v.t_stage_rect(&c.ui);
            gchk("E9 Photos (docked bars): the photo lies between the top and bottom bar", (r.y - 48.0).abs() < 0.5 && (r.y + r.h - (c.ui.h - 48.0)).abs() < 0.5, &format!("(stage y {} to {}, window {})", r.y, r.y + r.h, c.ui.h));
            v.t_set_look(c, "Halo");
            Some(0.6)
        }
        5 => {
            let r = v.t_stage_rect(&c.ui);
            gchk("E9 Halo (floating bars): the photo fills the window", r.y.abs() < 0.5 && (r.h - c.ui.h).abs() < 0.5, &format!("(stage {} {})", r.y, r.h));
            // A12: full screen fades through
            G_N.store(c.gfx.stats.covers.load(Ordering::Relaxed), Ordering::Relaxed);
            v.t_act(c, "full");
            Some(0.6)
        }
        6 => {
            let n = c.gfx.stats.covers.load(Ordering::Relaxed) - G_N.load(Ordering::Relaxed);
            gchk("A12 full screen fades in through the window's colour", n == 1 && v.t_fullscreen(), &format!("({n} covers)"));
            v.t_act(c, "full");
            Some(0.6)
        }
        7 => {
            let n = c.gfx.stats.covers.load(Ordering::Relaxed) - G_N.load(Ordering::Relaxed);
            gchk("A12 leaving full screen fades too", n == 2 && !v.t_fullscreen(), &format!("({n} covers)"));
            // B18: delete the photo on screen (--test-bin): it fades away
            G_N.store(v.t_files() as u64, Ordering::Relaxed);
            v.t_act(c, "delete");
            gchk("B18 a deleted photo fades away (crossfade picture taken, the next file waits for it)", v.t_pending_go() && c.ui.shot.as_deref().map(|s| s.starts_with("crossfade:")).unwrap_or(false), &format!("({:?})", c.ui.shot));
            Some(0.8)
        }
        8 => {
            let bin = util::arg("--test-bin").unwrap_or_default();
            let in_bin = std::path::Path::new(&bin).join("a_photo.jpg").exists();
            gchk("B18 then the next photo shows; the file is in the (test) bin", v.t_cur_name() == "b_photo.jpg" && in_bin && v.t_files() as u64 == G_N.load(Ordering::Relaxed) - 1, &format!("(on {}, in bin {in_bin})", v.t_cur_name()));
            // B24: trimmed after 30 s inactive, the pointer moving brings the neighbours back
            v.t_inactive(c, true);
            G_N.store(v.t_slots().0 as u64, Ordering::Relaxed);
            unsafe {
                use windows::Win32::Foundation::{LPARAM, WPARAM};
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(HWND(v.t_hwnd() as _)), windows::Win32::UI::WindowsAndMessaging::WM_MOUSEMOVE, WPARAM(0), LPARAM(200 | (200 << 16)));
            }
            Some(1.0)
        }
        9 => {
            let (n0, n1) = (G_N.load(Ordering::Relaxed), v.t_slots().0 as u64);
            gchk("B24 the pointer moving over the window loads the neighbours again", n0 <= 1 && n1 > n0, &format!("({n0} -> {n1} pictures held)"));
            // B23: a file arrives: listed again off the window's thread
            let dir = v.t_cur_path().parent().map(|p| p.to_path_buf()).unwrap_or_default();
            let _ = std::fs::copy(dir.join("c_photo.jpg"), dir.join("g_new.jpg"));
            G_N.store(v.t_files() as u64, Ordering::Relaxed);
            Some(1.5)
        }
        10 => {
            let t = v.t_relist_threads;
            gchk("B23 a new file: the folder is listed again on another thread", v.t_files() as u64 == G_N.load(Ordering::Relaxed) + 1 && t.map(|(a, b)| a != b && a != 0).unwrap_or(false), &format!("({} files, threads {t:?})", v.t_files()));
            // on to the video
            for _ in 0..8 {
                if v.t_cur_name() == "d_video.mp4" {
                    break;
                }
                v.t_step(c, 1);
            }
            Some(1.5)
        }
        11 => {
            gchk("on the video", v.t_cur_name() == "d_video.mp4", &v.t_cur_name());
            v.t_toggle_stats(&mut c.ui);
            if let Some(p) = v.t_player() {
                p.set_playing(false);
            }
            Some(1.2)
        }
        12 => {
            v.t_stats_due();
            Some(1.2)
        }
        13 => {
            let t = v.t_stats_text(&c.ui);
            gchk("C15 stats box on a paused video says \"paused\"", t.contains("\npaused\n"), &format!("({})", t.replace('\n', " | ")));
            if let Some(p) = v.t_player() {
                p.set_playing(true);
            }
            Some(1.2)
        }
        14 => {
            v.t_stats_due();
            Some(1.2)
        }
        15 => {
            let t = v.t_stats_text(&c.ui);
            gchk("C15 then playing: rates again", t.contains("pictures "), &format!("({})", t.replace('\n', " | ")));
            let log = std::fs::read_to_string(util::arg("--playback-log").unwrap_or_default()).unwrap_or_default();
            gchk("C15 every second goes to playback.txt", log.lines().count() >= 2 && log.contains("d_video.mp4") && log.contains("paused"), &format!("({} lines)", log.lines().count()));
            v.t_toggle_stats(&mut c.ui);
            // C14: Windows' default speakers change: the sound goes over and plays on
            G_N.store(v.t_player().and_then(|p| p.sound_state(|s| s.restarts)).unwrap_or(0) as u64, Ordering::Relaxed);
            G_POS.store((v.t_player().map(|p| p.position()).unwrap_or(0.0) * 1000.0) as u64, Ordering::Relaxed);
            crate::sound::TEST_MOVED.store(true, Ordering::Relaxed);
            Some(2.5)
        }
        16 => {
            let r = v.t_player().and_then(|p| p.sound_state(|s| s.restarts)).unwrap_or(0) as u64;
            let pos = (v.t_player().map(|p| p.position()).unwrap_or(0.0) * 1000.0) as u64;
            gchk("C14 the default speakers changed: the sound opened them again and plays on", r == G_N.load(Ordering::Relaxed) + 1 && pos > G_POS.load(Ordering::Relaxed) + 1000, &format!("(restarts {} -> {r}, at {} -> {pos} ms)", G_N.load(Ordering::Relaxed), G_POS.load(Ordering::Relaxed)));
            // A12: the mini player fades through too
            G_N.store(c.gfx.stats.covers.load(Ordering::Relaxed), Ordering::Relaxed);
            v.t_act(c, "mini");
            Some(1.0)
        }
        17 => {
            let n = c.gfx.stats.covers.load(Ordering::Relaxed) - G_N.load(Ordering::Relaxed);
            let (small, _, mid) = v.t_small(&c.ui);
            gchk("A12 the mini player fades in through black", n == 1 && v.t_mini(), &format!("({n})"));
            gchk("A7 the mini player counts as small: the middle play button 0.7 as big", small && mid.map(|w| (w - 50.0).abs() < 1.0).unwrap_or(true), &format!("({mid:?})"));
            v.t_act(c, "mini");
            Some(1.0)
        }
        18 => {
            // C7: a Medal clip (ready mix, game, mic): every source at its Sound volume, the mix silent
            crate::tracks::set_gains(&[100, 0]);
            for _ in 0..8 {
                if v.t_cur_name() == "f_medal.mp4" {
                    break;
                }
                v.t_step(c, 1);
            }
            Some(3.0)
        }
        19 => {
            let n = v.t_player().and_then(|p| p.sound_state(|s| s.tracks)).unwrap_or(99);
            gchk("C7 soundVol=100,0 on a Medal clip: only the game is heard (one track)", v.t_cur_name() == "f_medal.mp4" && n == 1, &format!("({} {n} tracks)", v.t_cur_name()));
            crate::tracks::set_gains(&[]);
            v.t_step(c, -1);
            Some(1.5)
        }
        20 => {
            v.t_step(c, 1);
            Some(3.0)
        }
        21 => {
            let n = v.t_player().and_then(|p| p.sound_state(|s| s.tracks)).unwrap_or(99);
            gchk("C7 default Sound volumes: game and mic at 100 %, not the ready mix (two tracks)", n == 2, &format!("({} {n} tracks)", v.t_cur_name()));
            Some(0.1)
        }
        _ => {
            let n = G_BAD.load(Ordering::Relaxed);
            glog(&format!("gaps2: {}", if n == 0 { "ok".to_string() } else { format!("{n} FAILED") }));
            util::log("test gaps2 end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}

// `--test corners` (GAPS E8): a see-through look (Liquid Glass) rounds the window: a rounded region, the left edge
// resizes the window (its own hit test: Windows' resize borders lie outside the region), the corner's pixel is
// outside the region; a solid look (Halo) has square corners again. (Maximized is not tried: a hidden test window must never be shown in an activating way.) The look of it is judged on
// the real screen (tests\visible-corners.sh).
pub fn corners(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    use windows::Win32::Foundation::{LPARAM, POINT, RECT, WPARAM};
    use windows::Win32::Graphics::Gdi::{ClientToScreen, CreateRectRgn, DeleteObject, GetWindowRgn, PtInRegion, GDI_REGION_TYPE};
    use windows::Win32::UI::WindowsAndMessaging::*;
    let h = HWND(v.t_hwnd() as _);
    let region = |x: i32, y: i32| -> (i32, bool) {
        unsafe {
            let rgn = CreateRectRgn(0, 0, 0, 0);
            let t: GDI_REGION_TYPE = GetWindowRgn(h, rgn);
            // client point -> window point
            let (mut wr, mut o) = (RECT::default(), POINT { x, y });
            let _ = GetWindowRect(h, &mut wr);
            let _ = ClientToScreen(h, &mut o);
            let inside = PtInRegion(rgn, o.x - wr.left, o.y - wr.top).as_bool();
            let _ = DeleteObject(rgn.into());
            (t.0, inside)
        }
    };
    let hit = |x: i32, y: i32| -> isize {
        unsafe {
            let mut o = POINT { x, y };
            let _ = ClientToScreen(h, &mut o);
            SendMessageW(h, WM_NCHITTEST, Some(WPARAM(0)), Some(LPARAM(((o.y as isize & 0xffff) << 16) | (o.x as isize & 0xffff)))).0
        }
    };
    match step {
        1 => {
            G_BAD.store(0, Ordering::Relaxed);
            v.t_set_look(c, "Glass");
            Some(0.8)
        }
        2 => {
            let (cw, ch) = ((c.ui.w * c.ui.scale) as i32, (c.ui.h * c.ui.scale) as i32);
            let (t, corner_in) = region(0, 0);
            let (_, mid_in) = region(cw / 2, ch / 2);
            let r = crate::window::ROUND.with(|x| x.get());
            // (5 Dec 2026, chat 3: square on Windows 10, smooth rounding is Windows 11's own; `--round-always` = the
            // old rounded region)
            if util::flag("--round-always") {
                gchk("E8 Liquid Glass (see-through), --round-always: a rounded region, the corner pixel cut off", t >= 2 && !corner_in && mid_in && r > 0 && c.ui.window_round == r as f32, &format!("(region type {t}, radius {r} px)"));
            } else {
                gchk("E8 Liquid Glass (see-through): square corners (no region: Windows 10 can't do smooth ones with its glass)", t == 0 && corner_in == false && c.ui.window_round == 0.0, &format!("(region type {t}, radius {r} px)"));
            }
            let (l, b, bl) = (hit(2, ch / 2), hit(cw / 2, ch - 2), hit(3, ch - 3));
            gchk("E8 the window's own edges resize it", l == HTLEFT as isize && b == HTBOTTOM as isize && bl == HTBOTTOMLEFT as isize, &format!("(left {l}, bottom {b}, corner {bl})"));
            let out = util::arg("--out").unwrap_or_else(|| ".".into());
            util::grab_window(h, &format!("{out}\\corners_glass.png"));
            v.t_set_look(c, "Halo");
            Some(0.8)
        }
        3 => {
            let (t, _) = region(0, 0);
            gchk("E8 a solid look (Halo): square corners, Windows' own resize borders", t == 0 && c.ui.window_round == 0.0, &format!("(region type {t})"));
            Some(0.1)
        }
        _ => {
            let n = G_BAD.load(Ordering::Relaxed);
            util::log(&format!("test gaps2: corners: {}", if n == 0 { "ok".to_string() } else { format!("{n} FAILED") }));
            util::log("test corners end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}

// `--test volsteps` (4 Dec 2026, the user: the slider's wheel paused at exactly 100 % when crossing it, 91 -> 100 ->
// 111): the slider's wheel steps 10, the speaker's 5, both from the real value, never catching on 100; a DRAG of the
// slider still catches on 100 (1.x). -File a video. Mixed sequences from odd values, up and down, down to 1 %.
pub fn volsteps(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    // (where, notches, expected % after)
    // (the user's rule, 1 Dec, restated 12 Dec: slider 10 a notch, speaker 5, no stop at 100, the +1 offset kept.
    // "tslider" / "tspeaker": a precise touchpad, the notch in ten tenths: nothing moves until the tenth tenth, then
    // ONE step of that control's size (audit item 11 must not change the step size))
    const SEQ: &[(&str, f32, i32)] = &[
        ("start", 0.0, 91), ("slider", 1.0, 101), ("slider", 1.0, 111), ("speaker", -1.0, 106), ("speaker", -1.0, 101),
        ("slider", -1.0, 91), ("speaker", 1.0, 96), ("slider", 1.0, 106), ("slider", -1.0, 96), ("speaker", 1.0, 101),
        ("slider", -1.0, 91), ("slider", -1.0, 81), ("slider", -1.0, 71), ("slider", -1.0, 61), ("slider", -1.0, 51),
        ("slider", -1.0, 41), ("slider", -1.0, 31), ("slider", -1.0, 21), ("slider", -1.0, 11), ("slider", -1.0, 1),
        ("speaker", 1.0, 6), ("slider", 1.0, 16), ("speaker", 1.0, 21), ("start", 0.0, 37), ("slider", 1.0, 47),
        ("speaker", 1.0, 52), ("slider", 1.0, 62), ("speaker", -1.0, 57), ("start", 0.0, 99), ("slider", 1.0, 109),
        ("slider", -1.0, 99), ("speaker", 1.0, 104), ("speaker", -1.0, 99), ("speaker", -1.0, 94), ("slider", 1.0, 104),
        ("start", 0.0, 91), ("tslider", 1.0, 101), ("tslider", 1.0, 111), ("tspeaker", -1.0, 106), ("tslider", -1.0, 96),
        ("tspeaker", 1.0, 101), ("tspeaker", -1.0, 96), ("tslider", -1.0, 86), ("start", 0.0, 11), ("tslider", -1.0, 1),
        ("tspeaker", 1.0, 6), ("tslider", 1.0, 16),
    ];
    let bad = |what: &str, ok: bool, d: &str| gchk(&format!("volsteps: {what}"), ok, d);
    match step {
        1 => {
            G_BAD.store(0, Ordering::Relaxed);
            v.t_bars(c.ui, true);
            Some(0.8)
        }
        s if (s as usize) < SEQ.len() + 2 => {
            v.t_bars(c.ui, true);
            if c.ui.layout_dirty {
                c.ui.layout();
            }
            let (wh, n, want) = SEQ[s as usize - 2];
            let (spk, sl) = v.t_vol_spots(c.ui);
            match wh {
                "start" => v.t_volume(c, want as f32 / 100.0, false),
                "slider" => match sl {
                    Some((x, y)) => v.t_wheel(c, x, y, n),
                    None => bad("the slider is shown", false, ""),
                },
                "tslider" | "tspeaker" => match if wh == "tslider" { sl } else { spk } {
                    Some((x, y)) => {
                        let before = (v.t_vol() * 100.0).round() as i32;
                        for k in 0..10 {
                            if k == 9 {
                                v.t_events(c);
                                let mid = (v.t_vol() * 100.0).round() as i32;
                                bad(&format!("{wh}: nine tenths of a notch move nothing"), mid == before, &format!("({before} -> {mid} %)"));
                            }
                            v.t_wheel(c, x, y, n * 0.1);
                        }
                    }
                    None => bad("the control is shown", false, ""),
                },
                _ => match spk {
                    Some((x, y)) => v.t_wheel(c, x, y, n),
                    None => bad("the speaker is shown", false, ""),
                },
            }
            v.t_events(c);
            let got = (v.t_vol() * 100.0).round() as i32;
            bad(&format!("{wh} {} -> {want} %", if n > 0.0 { "up" } else if n < 0.0 { "down" } else { "set" }), got == want, &format!("(got {got} %)"));
            Some(0.15)
        }
        s if s as usize == SEQ.len() + 2 => {
            // a drag still catches on 100 %: press on the thumb's place for 50 %, drag to just past 100 %
            v.t_volume(c, 0.5, false);
            let r = v.t_vol_slider_rect(c.ui);
            if let Some(r) = r {
                let x_of = |pct: f32| r.x + 10.0 + (r.w - 20.0) * pct / 200.0;
                c.ui.mouse_move(x_of(50.0), r.cy());
                c.ui.mouse_down(x_of(50.0), r.cy());
                for p in [60.0, 80.0, 95.0, 102.0] {
                    c.ui.mouse_move(x_of(p), r.cy());
                    v.t_events(c);
                }
                let got = (v.t_vol() * 100.0).round() as i32;
                c.ui.mouse_up(x_of(102.0), r.cy());
                v.t_events(c);
                bad("a drag to 102 % catches on 100 %", got == 100, &format!("(got {got} %)"));
            } else {
                bad("the slider is there for the drag", false, "");
            }
            Some(0.3)
        }
        _ => {
            let n = G_BAD.load(Ordering::Relaxed);
            util::log(&format!("test volsteps: {}", if n == 0 { "ok".to_string() } else { format!("{n} FAILED") }));
            util::log("test volsteps end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}

/// Detail in a box of the window (DIPs): the mean squared step between neighbouring pixels (sharp = high, frost = low).
fn detail(px: &[u8], w: usize, h: usize, s: f32, r: Rect) -> f32 {
    let (x0, y0) = ((r.x * s) as usize, (r.y * s) as usize);
    let (x1, y1) = (((r.x + r.w) * s) as usize, ((r.y + r.h) * s) as usize);
    let (mut sum, mut n) = (0f32, 0f32);
    for y in y0..y1.min(h) {
        for x in x0 + 1..x1.min(w) {
            let i = (y * w + x) * 4;
            // (squared: a blurred edge spreads the same total step over many small ones)
            sum += (0..3).map(|k| (px[i + k] as f32 - px[i - 4 + k] as f32).powi(2)).sum::<f32>();
            n += 1.0;
        }
    }
    sum / n.max(1.0)
}

/// `--test glasspreview` (5 Dec 2026): first a preview (Settings stepped back while the Glass slider was dragged);
/// removed the same day (Settings should stay as it is). Now: pressing and dragging the Glass slider
/// changes the glass (frost 0 -> 1) and Settings stays exactly as it was (no preview, opacity 1, no own layer, the
/// video behind Settings as blurred as before); letting go changes nothing either.
pub fn glasspreview(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let mut chk = |what: &str, ok: bool, d: String| {
        if !ok {
            BAD.fetch_add(1, Ordering::Relaxed);
        }
        log_t("glasspreview", &format!("{what}: {} {d}", if ok { "ok" } else { "FAILED" }));
    };
    let shot = |v: &Viewer, n: &str| {
        let out = util::arg("--out").unwrap_or_else(|| ".".into());
        let _ = util::grab_window(HWND(v.t_hwnd() as _), &format!("{out}\\{n}.png"));
    };
    match step {
        1 => {
            BAD.store(0, Ordering::Relaxed);
            v.t_act(c, "settings");
            Some(0.6)
        }
        2 => {
            let pages = v.t_settings_pages();
            if let Some(i) = pages.iter().position(|p| *p == "Appearance") {
                v.t_settings_page(c, i);
            }
            Some(0.6)
        }
        3 => {
            shot(v, "gp_1_settings");
            let (_, _, _, vb) = v.t_glass_state(&mut c.ui);
            D0.store(vb.to_bits(), Ordering::Relaxed);
            let ok = v.t_glass_drag(c, 0.0, false);
            chk("the Glass slider can be pressed", ok, String::new());
            Some(0.6)
        }
        4 => {
            let vb0 = f32::from_bits(D0.load(Ordering::Relaxed));
            let (on, op, lay, vb) = v.t_glass_state(&mut c.ui);
            chk("pressed: no preview", !on, String::new());
            chk("pressed: Settings stays as it is", (op - 1.0).abs() < 0.01, format!("(opacity {op:.2})"));
            chk("pressed: the slider has no layer of its own", !lay, String::new());
            chk("pressed: the video behind Settings stays as blurred", (vb - vb0).abs() < 0.5, format!("(blur {vb0:.1} -> {vb:.1})"));
            shot(v, "gp_2_drag0");
            v.t_glass_drag(c, 100.0, false);
            Some(0.6)
        }
        5 => {
            let (on, op, ..) = v.t_glass_state(&mut c.ui);
            chk("dragged: frost 1", (c.ui.theme.frost - 1.0).abs() < 0.001, String::new());
            chk("dragged: Settings stays as it is", !on && (op - 1.0).abs() < 0.01, format!("(opacity {op:.2})"));
            shot(v, "gp_3_drag100");
            v.t_glass_drag(c, 100.0, true);
            Some(0.8)
        }
        6 => {
            let (on, op, lay, _) = v.t_glass_state(&mut c.ui);
            chk("let go: still no preview, Settings as it was", !on && (op - 1.0).abs() < 0.01 && !lay, format!("(opacity {op:.2})"));
            shot(v, "gp_4_back");
            v.t_close_settings(c);
            Some(0.5)
        }
        _ => {
            let bad = BAD.load(Ordering::Relaxed);
            log_t("glasspreview", &format!("glasspreview: {}", if bad == 0 { "ok".to_string() } else { format!("{bad} FAILED") }));
            util::log("test glasspreview end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}
static D0: AtomicU32 = AtomicU32::new(0);
fn log_t(test: &str, s: &str) {
    util::log(&format!("test {test}: {s}"));
}
