// `--test edgeseek` (30 Nov 2026: every video view must have a time bar that can be clicked and dragged; Ink's
// position line and every mini player's line only showed the place). Start on a video (tests\flash\a60.mp4).
// For every look (`--looks`, default all 8) in the normal window and in the mini player, with real window messages
// (WM_MOUSEMOVE / WM_LBUTTONDOWN / UP posted to the window, the way a mouse hands them over):
//   - there is a time bar, and the window's own hit test finds it at its lowest pixels (nothing lies over it),
//   - pointing at it grows Ink's / the mini player's edge line (a picture of it is kept: seek_<look>_<mode>_near),
//   - a press at 25 % jumps there, a drag to 75 % follows (the picture moves with it: the player's place),
//   - letting go plays on as before, the file is the same, the mini player did not move and was not paused / played
//     by the press,
//   - Ink with the line set to Off still has the time bar (unseen until pointed at).
// Hidden and silent.
use crate::util::{self, Rect};
use crate::ui::Id;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::sync::Mutex;
use windows::Win32::Foundation::{HWND, LPARAM, RECT, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::*;

fn log(s: &str) {
    util::log(&format!("test edgeseek: {s}"));
}

struct St {
    combo: usize,
    phase: u32,
    bad: u32,
    done: u32,
    rect: Option<Rect>,
    win: RECT,
    playing: bool,
    name: String,
}
static ST: Mutex<Option<St>> = Mutex::new(None);

fn post(v: &Viewer, c: &Ctx, msg: u32, wp: usize, x: f32, y: f32) {
    let (px, py) = (((x * c.ui.scale) as i32 + c.ui.origin_px.0), ((y * c.ui.scale) as i32 + c.ui.origin_px.1));
    let lp = LPARAM(((py as isize) << 16) | (px as isize & 0xffff));
    unsafe {
        let _ = PostMessageW(Some(HWND(v.t_hwnd() as _)), msg, WPARAM(wp), lp);
    }
}
fn win_rect(v: &Viewer) -> RECT {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(HWND(v.t_hwnd() as _), &mut r);
    }
    r
}
fn grab(v: &Viewer, n: &str) {
    let out = util::arg("--out").unwrap_or_else(|| ".".into());
    let _ = util::grab_window(HWND(v.t_hwnd() as _), &format!("{out}\\{n}.png"));
}

pub fn edgeseek(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let looks: Vec<&str> = v.test.as_ref().map(|t| t.looks.clone()).unwrap_or_default();
    // (look, mini, Ink's line setting)
    let mut combos: Vec<(&str, bool, u32)> = Vec::new();
    for l in &looks {
        combos.push((l, false, 1));
        combos.push((l, true, 1));
    }
    if looks.contains(&"Ink") {
        combos.push(("Ink", false, 2));
    }
    if step == 1 {
        if v.t_player().is_none() || !v.t_shown_is_cur() {
            return None;
        }
        *ST.lock().unwrap() = Some(St { combo: 0, phase: 0, bad: 0, done: 0, rect: None, win: RECT::default(), playing: false, name: String::new() });
        return Some(0.3);
    }
    let mut g = ST.lock().unwrap();
    let st = g.as_mut().unwrap();
    let Some(&(look, mini, edge)) = combos.get(st.combo) else {
        log(&format!("{} time bars clicked and dragged: {}", st.done, if st.bad == 0 { "ok".to_string() } else { format!("{} things FAILED", st.bad) }));
        util::log("test edgeseek end");
        c.acts.push(Act::Close);
        return Some(10.0);
    };
    let tag = format!("{look}{}{}", if mini { " mini" } else { "" }, if edge == 2 { " line off" } else { "" });
    let file = format!("seek_{}_{}{}", look.to_lowercase(), if mini { "mini" } else { "normal" }, if edge == 2 { "_off" } else { "" });
    let mut fail = |st: &mut St, what: String| {
        st.bad += 1;
        log(&format!("  WRONG {tag}: {what}"));
    };
    match st.phase {
        0 => {
            if v.t_mini() != mini && v.t_mini() {
                v.t_act(c, "mini");
                return Some(0.6);
            }
            v.t_set_look(c, look);
            v.t_set_edge(c, edge);
            if mini && !v.t_mini() {
                v.t_act(c, "mini");
            }
            st.phase = 1;
            Some(0.8)
        }
        1 => {
            v.t_bars(c.ui, true);
            let Some(r) = v.t_seek_rect(c.ui) else {
                fail(st, "no time bar".into());
                st.combo += 1;
                st.phase = 0;
                return Some(0.1);
            };
            // the window's own hit test at the bar's lowest pixels and at the line's height when grown
            let seek = v.t_seek_id();
            for (fx, y) in [(0.25, r.b() - 1.5), (0.5, r.b() - 11.0), (0.9, r.b() - 3.0)] {
                let x = r.x + r.w * fx;
                if c.ui.hit(x, y) != seek {
                    let n = c.ui.hit(x, y).map(|h| c.ui.n(h).name.clone()).unwrap_or_default();
                    fail(st, format!("at {x:.0},{y:.0} the press would go to \"{n}\", not the time bar"));
                }
            }
            st.rect = Some(r);
            st.win = win_rect(v);
            st.playing = v.t_player().map(|p| p.playing()).unwrap_or(false);
            st.name = v.t_cur_name();
            post(v, c, WM_MOUSEMOVE, 0, r.x + r.w * 0.5, r.b() - 4.0);
            st.phase = 2;
            Some(0.4)
        }
        2 => {
            grab(v, &format!("{file}_near"));
            let r = st.rect.unwrap();
            post(v, c, WM_LBUTTONDOWN, 1, r.x + 12.0 + (r.w - 24.0) * 0.25, r.b() - 4.0);
            st.phase = 3;
            Some(0.35)
        }
        3 => {
            let (pos, d) = v.t_player().map(|p| (p.position(), p.duration())).unwrap_or((0.0, 1.0));
            let f = pos / d.max(0.001);
            if (f - 0.25).abs() > 0.04 {
                fail(st, format!("a press at 25 % went to {:.1} %", f * 100.0));
            }
            if !v.t_seek_dragging(c.ui) {
                fail(st, "the press did not take hold of the time bar".into());
            }
            let r = st.rect.unwrap();
            post(v, c, WM_MOUSEMOVE, 1, r.x + 12.0 + (r.w - 24.0) * 0.75, r.b() - 30.0);
            st.phase = 4;
            Some(0.35)
        }
        4 => {
            let (pos, d) = v.t_player().map(|p| (p.position(), p.duration())).unwrap_or((0.0, 1.0));
            let f = pos / d.max(0.001);
            if (f - 0.75).abs() > 0.04 {
                fail(st, format!("dragged to 75 %, the video is at {:.1} %", f * 100.0));
            }
            grab(v, &format!("{file}_drag"));
            let r = st.rect.unwrap();
            post(v, c, WM_LBUTTONUP, 0, r.x + 12.0 + (r.w - 24.0) * 0.75, r.b() - 30.0);
            st.phase = 5;
            Some(0.5)
        }
        _ => {
            let playing = v.t_player().map(|p| p.playing()).unwrap_or(false);
            if playing != st.playing {
                fail(st, format!("after letting go it is {} (it was {})", if playing { "playing" } else { "paused" }, if st.playing { "playing" } else { "paused" }));
            }
            if v.t_cur_name() != st.name {
                fail(st, format!("the file changed to {}", v.t_cur_name()));
            }
            let w = win_rect(v);
            if (w.left, w.top, w.right, w.bottom) != (st.win.left, st.win.top, st.win.right, st.win.bottom) {
                fail(st, "the window moved or changed its size".into());
            }
            if v.t_seek_dragging(c.ui) {
                fail(st, "the time bar is still held after letting go".into());
            }
            // the pointer leaves: the line goes back to rest
            post(v, c, WM_MOUSEMOVE, 0, c.ui.w * 0.5, c.ui.h * 0.4);
            log(&format!("{tag}: time bar {:.0}x{:.0} at the bottom: clicked, dragged, let go", st.rect.unwrap().w, st.rect.unwrap().h));
            st.done += 1;
            st.combo += 1;
            st.phase = 0;
            Some(0.3)
        }
    }
}

// ---------------------------------------------------------------------- tiny pictures: smooth at fit, hard pixels zoomed in
/// `--test tinypx` (start on tests\tiny\a_tiny.png: a 40 x 30 photo and a 32 x 18 GIF). The user, 30 Nov 2026: a tiny picture just enlarged to
/// fit the window is smooth; zoomed in a lot it shows hard square pixels; the same for photos and GIFs. For the tiny
/// photo and the GIF: the window's picture at fit and zoomed in, measured in its middle: the share of neighbouring
/// screen pixels that differ at all. Smooth enlargement changes a little from nearly every pixel to the next; hard
/// pixels (4+ screen pixels each) change only at a square's edge (at most a quarter of the pairs).
static TP: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn steps(v: &Viewer) -> Option<f32> {
    let (px, w, h) = util::grab_pixels(HWND(v.t_hwnd() as _))?;
    let (w, h) = (w as usize, h as usize);
    let (x0, y0, n) = (w / 2 - 60, h / 2 - 60, 120usize);
    let (mut diff, mut all) = (0u32, 0u32);
    for y in y0..y0 + n {
        for x in x0..x0 + n {
            let a = (y * w + x) * 4;
            let b = a + 4;
            let d = (0..3).map(|k| (px[a + k] as i32 - px[b + k] as i32).abs()).max().unwrap_or(0);
            all += 1;
            if d > 1 {
                diff += 1;
            }
        }
    }
    Some(diff as f32 / all.max(1) as f32)
}

pub fn tinypx(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let tlog = |s: &str| util::log(&format!("test tinypx: {s}"));
    match step {
        1 => {
            if !v.t_shown_is_cur() {
                return None;
            }
            TP.lock().unwrap().clear();
            Some(0.6)
        }
        2 | 5 => {
            let f = steps(v).unwrap_or(-1.0);
            grab(v, &format!("tiny_{}_fit", if step == 2 { "photo" } else { "gif" }));
            TP.lock().unwrap().push(format!("{f:.3}"));
            v.t_act(c, "zoomin");
            v.t_act(c, "zoomin");
            Some(0.8)
        }
        3 | 6 => {
            let z = steps(v).unwrap_or(-1.0);
            let what = if step == 3 { "photo" } else { "gif" };
            grab(v, &format!("tiny_{what}_zoomed"));
            let fit: f32 = TP.lock().unwrap().last().and_then(|s| s.parse().ok()).unwrap_or(-1.0);
            let ok = fit > 0.15 && z >= 0.0 && z <= 0.3 && fit >= 5.0 * z.max(0.01);
            tlog(&format!("{what} ({}): neighbours that differ: at fit {:.0} % (smooth), zoomed in {:.0} % (hard pixels): {}", v.t_cur_name(), fit * 100.0, z * 100.0, if ok { "ok" } else { "FAILED" }));
            v.t_act(c, "fit");
            Some(0.6)
        }
        4 => {
            for _ in 0..20 {
                v.t_step(c, 1);
                if v.t_cur_name().ends_with(".gif") {
                    break;
                }
            }
            Some(1.0)
        }
        _ => {
            util::log("test tinypx end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}


// ---------------------------------------------------------------------- settings shared between windows (E4)
/// `--test sharesync` (start on tests\flash\a60.mp4 with -Set "autoplay=1"). 1.x: "Several FastViewer windows share
/// settings: a change in one reaches the others when you switch to them." Until 30 Nov 2026 2.0 took the look and the
/// order over, but not Repeat, pitch, volume, mute, Even out volume, the bars' places, the strip, the skip seconds
/// or the mini player's speaker, and an open Settings page kept the old values. The test writes the settings file as
/// another window would (its own copy, --settings), makes the window active again (WM_ACTIVATE) and checks each one.
pub fn sharesync(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let tlog = |s: &str| util::log(&format!("test sharesync: {s}"));
    match step {
        1 => {
            if v.t_player().is_none() || !v.t_shown_is_cur() {
                return None;
            }
            v.t_act(c, "settings");
            Some(0.6)
        }
        2 => {
            let mut s2 = v.s.clone();
            s2.repeat = !v.s.repeat;
            s2.volume = 0.37;
            s2.muted = false;
            s2.keep_pitch = !v.s.keep_pitch;
            s2.strip = !v.s.strip;
            s2.skip_forward = if v.s.skip_forward == 15 { 30 } else { 15 };
            let key = format!("{}.at", v.t_bar_key(c.ui, "video"));
            s2.set_line(&key, "left,top,40,120");
            *SS.lock().unwrap() = Some((v.t_pill_rect(c.ui, "video"), s2.clone(), v.t_bar_buttons(c.ui)));
            crate::settings::save(&s2);
            // (a file time the window has not seen: as if another window wrote it a moment later)
            std::thread::sleep(std::time::Duration::from_millis(30));
            crate::settings::save(&s2);
            unsafe {
                let _ = PostMessageW(Some(HWND(v.t_hwnd() as _)), WM_ACTIVATE, WPARAM(0), LPARAM(0));
                let _ = PostMessageW(Some(HWND(v.t_hwnd() as _)), WM_ACTIVATE, WPARAM(1), LPARAM(0));
            }
            Some(0.8)
        }
        3 => {
            let rows = v.t_settings_controls(c.ui);
            let ok = !rows.is_empty() && v.t_settings_cur() < 99;
            tlog(&format!("the open Settings page was made again: {} ({} controls)", if ok { "ok" } else { "FAILED" }, rows.len()));
            if !ok {
                BAD.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            v.t_close_settings(c);
            Some(0.6)
        }
        4 => {
            let (pill0, s2, btns0) = SS.lock().unwrap().take().unwrap();
            let mut bad = BAD.load(std::sync::atomic::Ordering::Relaxed);
            let mut chk = |what: &str, ok: bool, detail: String| {
                if !ok {
                    bad += 1;
                }
                tlog(&format!("{what}: {} {detail}", if ok { "ok" } else { "FAILED" }));
            };
            chk("the window took the file over", v.s.repeat == s2.repeat && v.s.volume == s2.volume && v.s.strip == s2.strip, String::new());
            let lp = v.t_player().and_then(|p| p.t_looping());
            chk("Repeat reached the playing video", lp.is_some() == s2.repeat, format!("(repeat {}, the player's loop {:?})", s2.repeat, lp));
            let (kp, gain) = *crate::player::LAST_SOUND.lock().unwrap();
            chk("the volume and same pitch reached the playing video", kp == s2.keep_pitch && (gain - v.t_gain()).abs() < 0.02 && v.s.volume == 0.37, format!("(keep pitch {kp}, gain {gain:.2}: volume 0.37 x the file's level)"));
            let pill = v.t_pill_rect(c.ui, "video");
            chk("the video bar moved where the other window put it", pill.map(|p| (p.x - 40.0).abs() < 2.0 && (p.y - 120.0).abs() < 2.0).unwrap_or(false), format!("(was {:?}, now {:?})", pill0.map(|p| (p.x, p.y)), pill.map(|p| (p.x, p.y))));
            let btns = v.t_bar_buttons(c.ui);
            chk("the skip button shows the other window's seconds", btns != btns0, String::new());
            chk("the thumbnail strip is shown / hidden as there", v.t_strip_shown(c.ui) == s2.strip, format!("(strip {})", s2.strip));
            tlog(&format!("settings taken over from another window: {}", if bad == 0 { "ok".to_string() } else { format!("{bad} FAILED") }));
            Some(0.3)
        }
        _ => {
            util::log("test sharesync end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}
type Shared = (Option<Rect>, crate::settings::Settings, String);
static SS: Mutex<Option<Shared>> = Mutex::new(None);
static BAD: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);


// ---------------------------------------------------------------------- the welcome screen (GAPS E2)
/// `--test welcome2` (tests\run3.ps1 -File none -Extra "--recent <a file> --welcome-thumbs"; the test writes that
/// recent list itself). 1.x 1.27.0: "Open a photo, video or song", "Drag a file or folder here, or press <Open key>.",
/// a Settings button beside "Open a file", up to 5 recent files and folders with a thumbnail, their name and folder,
/// "Clear recent", right-click a row: Remove from Recent / Clear recent, the list filled again when the window
/// becomes active. Also checks that the top bar shows only the window's buttons (the user's choice, 29 Nov 2026).
pub fn welcome2(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let tlog = |s: &str| util::log(&format!("test welcome2: {s}"));
    let rec = util::arg("--recent").unwrap_or_default();
    let root = std::path::PathBuf::from(util::arg("--settings").unwrap_or_default()).parent().and_then(|p| p.parent()).and_then(|p| p.parent()).and_then(|p| p.parent()).map(|p| p.to_path_buf()).unwrap_or_default();
    let names = |ui: &crate::ui::Ui| -> Vec<String> { (0..ui.nodes.len()).filter(|&i| ui.alive(i) && ui.nodes[i].shown && matches!(ui.nodes[i].kind, crate::ui::Kind::Button { .. })).map(|i| ui.nodes[i].name.clone()).collect() };
    let texts = |ui: &crate::ui::Ui| -> Vec<String> { (0..ui.nodes.len()).filter(|&i| ui.alive(i) && ui.nodes[i].shown).filter_map(|i| if let crate::ui::Kind::Label { text, .. } = &ui.nodes[i].kind { Some(text.clone()) } else { None }).collect() };
    let mut bad = |what: &str, ok: bool, detail: String| {
        if !ok {
            BAD.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        tlog(&format!("{what}: {} {detail}", if ok { "ok" } else { "FAILED" }));
    };
    match step {
        0 => {
            // 7 recents: 5 shown (newest first), one gone (not shown), a folder
            let t = root.clone();
            let list = [t.join("mixed").join("j_photo_wide.jpg"), t.join("mixed").join("gone_file.jpg"), t.join("mixed"), t.join("mixed").join("b_video_wide_16x9.mp4"), t.join("mixed").join("r_song_cover.mp3"), t.join("mixed").join("k_photo_tall.jpg"), t.join("mixed").join("l_photo_square.png")];
            let text: String = list.iter().map(|p| format!("{}\r\n", p.display())).collect();
            let _ = std::fs::write(&rec, text);
            BAD.store(0, std::sync::atomic::Ordering::Relaxed);
            // the window became active: the list is read again
            unsafe {
                let _ = PostMessageW(Some(HWND(v.t_hwnd() as _)), WM_ACTIVATE, WPARAM(1), LPARAM(0));
            }
            Some(1.5)
        }
        1 => {
            let tx = texts(c.ui);
            let bn = names(c.ui);
            bad("the heading", tx.iter().any(|t| t == "Open a photo, video or song"), String::new());
            bad("how to open, with the Open key", tx.iter().any(|t| t.starts_with("Drag a file or folder here, or press Ctrl+O")), String::new());
            bad("Open a file and Settings", bn.iter().any(|n| n == "Open a file") && bn.iter().any(|n| n == "Settings"), String::new());
            let rows = v.t_recent_rows();
            bad("5 recent rows, the one that is gone left out", rows.len() == 5 && !rows.iter().any(|r| r.contains("gone_file")), format!("({rows:?})"));
            bad("each row shows its folder", tx.iter().filter(|t| t.ends_with("mixed") || t.ends_with("tests")).count() >= 5, String::new());
            bad("Clear recent", bn.iter().any(|n| n == "Clear recent"), String::new());
            let top: Vec<&String> = bn.iter().filter(|n| !["Open a file", "Settings", "Clear recent", "Minimize", "Maximize", "Restore", "Close"].contains(&n.as_str()) && !rows.iter().any(|r| r.ends_with(n.as_str()))).collect();
            bad("the top bar: only the window's buttons (the user's choice)", top.is_empty(), format!("(also: {top:?})"));
            grab(v, "welcome2_list");
            Some(1.0)
        }
        2 => {
            bad("thumbnails from Windows on the rows", v.t_recent_thumbs(c.ui) >= 3, format!("({} of 5)", v.t_recent_thumbs(c.ui)));
            grab(v, "welcome2_thumbs");
            // right-click the first row: its menu
            let m = v.t_recent_context(c, 0);
            bad("right-click on a row: Remove from Recent / Clear recent", m.contains("Remove from Recent") && m.contains("Clear recent"), format!("({m})"));
            v.t_menu_pick(c, crate::viewer::menus::M_RECENT_REMOVE);
            Some(0.6)
        }
        3 => {
            let rows = v.t_recent_rows();
            let file = std::fs::read_to_string(&rec).unwrap_or_default();
            bad("Remove from Recent: the row and its line are gone (the next one moves up)", rows.len() == 5 && !rows.iter().any(|r| r.contains("j_photo_wide")) && !file.contains("j_photo_wide"), format!("({} rows)", rows.len()));
            // another window opened a file meanwhile: the list on activation
            let mut l: Vec<String> = file.lines().map(|s| s.to_string()).collect();
            l.insert(0, root.join("mixed").join("n_photo_verytall.jpg").display().to_string());
            let _ = std::fs::write(&rec, l.iter().map(|s| format!("{s}\r\n")).collect::<String>());
            unsafe {
                let _ = PostMessageW(Some(HWND(v.t_hwnd() as _)), WM_ACTIVATE, WPARAM(0), LPARAM(0));
                let _ = PostMessageW(Some(HWND(v.t_hwnd() as _)), WM_ACTIVATE, WPARAM(1), LPARAM(0));
            }
            Some(0.6)
        }
        4 => {
            let rows = v.t_recent_rows();
            bad("filled again when the window becomes active", rows.first().map(|r| r.contains("n_photo_verytall")).unwrap_or(false), format!("({rows:?})"));
            v.t_recent_clear(c);
            Some(0.6)
        }
        5 => {
            let rows = v.t_recent_rows();
            let file = std::fs::read_to_string(&rec).unwrap_or_default();
            bad("Clear recent: no rows, the list empty", rows.is_empty() && file.trim().is_empty(), String::new());
            let tx = texts(c.ui);
            let bn = names(c.ui);
            bad("after Clear recent the welcome screen is still there (heading, Open a file, Settings)", tx.iter().any(|t| t == "Open a photo, video or song") && bn.iter().any(|n| n == "Open a file") && bn.iter().any(|n| n == "Settings"), String::new());
            grab(v, "welcome2_cleared");
            let n = BAD.load(std::sync::atomic::Ordering::Relaxed);
            tlog(&format!("the welcome screen: {}", if n == 0 { "ok".to_string() } else { format!("{n} FAILED") }));
            util::log("test welcome2 end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
        _ => Some(1.0),
    }
}


// ---------------------------------------------------------------------- the play button in the middle, the dim (GAPS C1, C2)
/// `--test midplay` (start on tests\flash\a60.mp4; -Set "autoplay=0;hideDelay=1.5"; -Extra "--real-pointer" so the
/// controls fade by time as on the screen). 1.x: "Play/pause button in the middle (Show / Only when paused / Hide)",
/// smaller in a small viewing area; "Video dims slightly while controls show (optional); controls can also fade on a
/// paused video (optional)" (by default they stay while it is paused).
pub fn midplay(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let tlog = |s: &str| util::log(&format!("test midplay: {s}"));
    let looks: Vec<&str> = v.test.as_ref().map(|t| t.looks.clone()).unwrap_or_default();
    let mut chk = |what: String, ok: bool| {
        if !ok {
            BAD.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        tlog(&format!("{what}: {}", if ok { "ok" } else { "FAILED" }));
    };
    let playing = |v: &Viewer| v.t_player().map(|p| p.playing()).unwrap_or(false);
    let bright = |v: &Viewer, fx: f32, fy: f32| -> f32 {
        util::grab_pixels(HWND(v.t_hwnd() as _)).map(|(px, w, h)| {
            let (x, y) = ((w as f32 * fx) as usize, (h as f32 * fy) as usize);
            let i = (y * w as usize + x) * 4;
            (px[i] as f32 + px[i + 1] as f32 + px[i + 2] as f32) / 3.0
        }).unwrap_or(-1.0)
    };
    if step == 1 {
        if v.t_player().is_none() || !v.t_shown_is_cur() {
            return None;
        }
        BAD.store(0, std::sync::atomic::Ordering::Relaxed);
        return Some(0.5);
    }
    // per look: 6 steps
    let i = (step - 2) as usize;
    if i < looks.len() * 6 {
        let look = looks[i / 6];
        match i % 6 {
            0 => {
                v.t_set_look(c, look);
                v.t_bars(c.ui, true);
                Some(0.8)
            }
            1 => {
                let m = v.t_mid_play(c.ui);
                let (cx, cy) = (c.ui.w / 2.0, c.ui.h / 2.0);
                chk(format!("{look}: the play button in the middle, shown, centred {:?}", m.map(|(r, s)| (r.cx() as i32, r.cy() as i32, r.w as i32, s))), m.map(|(r, s)| s && (r.cx() - cx).abs() < 2.0 && (r.cy() - cy).abs() < 2.0 && r.w >= 70.0).unwrap_or(false));
                grab(v, &format!("mid_{}", look.to_lowercase()));
                if let Some((r, _)) = m {
                    post(v, c, WM_LBUTTONDOWN, 1, r.cx(), r.cy());
                    post(v, c, WM_LBUTTONUP, 0, r.cx(), r.cy());
                }
                Some(0.6)
            }
            2 => {
                chk(format!("{look}: a click on it plays"), playing(v));
                if let Some((r, _)) = v.t_mid_play(c.ui) {
                    post(v, c, WM_LBUTTONDOWN, 1, r.cx(), r.cy());
                    post(v, c, WM_LBUTTONUP, 0, r.cx(), r.cy());
                }
                Some(0.6)
            }
            3 => {
                chk(format!("{look}: a second click pauses"), !playing(v));
                // (while it played the controls faded by time)
                v.t_bars(c.ui, true);
                Some(0.8)
            }
            4 => {
                // the dim: the picture is darker while the controls show (a point clear of every bar and button)
                let on = bright(v, 0.3, 0.42);
                v.t_bars(c.ui, false);
                MP.lock().unwrap().0 = on;
                Some(0.8)
            }
            _ => {
                let off = bright(v, 0.3, 0.42);
                let on = MP.lock().unwrap().0;
                chk(format!("{look}: the video dims while the controls show ({on:.0} with them, {off:.0} without)"), on > 0.0 && on < off * 0.9 && on > off * 0.7);
                v.t_bars(c.ui, true);
                Some(0.3)
            }
        }
    } else {
        let j = i - looks.len() * 6;
        match j {
            0 => {
                // paused: the controls stay (1.x), past the hide delay
                v.t_set_look(c, "Halo");
                v.t_bars(c.ui, true);
                post(v, c, WM_MOUSEMOVE, 0, c.ui.w * 0.3, c.ui.h * 0.4);
                Some(2.6)
            }
            1 => {
                chk("a paused video keeps its controls past the hide delay".into(), v.t_bars_shown());
                v.s.fade_paused = true;
                post(v, c, WM_MOUSEMOVE, 0, c.ui.w * 0.31, c.ui.h * 0.41);
                Some(2.6)
            }
            2 => {
                chk("with \"Hide controls on a paused video too\" they fade".into(), !v.t_bars_shown());
                v.s.fade_paused = false;
                // "Only when paused"
                v.s.center_play = 1;
                v.t_rebuild_bars(c);
                v.t_bars(c.ui, true);
                Some(0.5)
            }
            3 => {
                chk("Only when paused: shown while paused".into(), v.t_mid_play(c.ui).map(|(_, s)| s).unwrap_or(false));
                v.t_toggle_play(c);
                Some(0.6)
            }
            4 => {
                chk("Only when paused: gone while playing".into(), v.t_mid_play(c.ui).map(|(_, s)| !s).unwrap_or(false));
                v.t_toggle_play(c);
                v.s.center_play = 2;
                v.t_rebuild_bars(c);
                Some(0.5)
            }
            5 => {
                chk("Hide: no button in the middle".into(), v.t_mid_play(c.ui).is_none());
                v.s.center_play = 0;
                v.t_rebuild_bars(c);
                v.t_act(c, "mini");
                Some(1.0)
            }
            6 => {
                let m = v.t_mid_play(c.ui);
                chk(format!("the mini player: a smaller button in the middle {:?}", m.map(|(r, _)| r.w)), m.map(|(r, s)| s && r.w < 60.0).unwrap_or(false));
                grab(v, "mid_mini");
                v.t_act(c, "mini");
                Some(0.6)
            }
            _ => {
                let n = BAD.load(std::sync::atomic::Ordering::Relaxed);
                tlog(&format!("the play button in the middle and the dim: {}", if n == 0 { "ok".to_string() } else { format!("{n} FAILED") }));
                util::log("test midplay end");
                c.acts.push(Act::Close);
                Some(10.0)
            }
        }
    }
}
static MP: Mutex<(f32,)> = Mutex::new((0.0,));


// ---------------------------------------------------------------------- folders with nothing to show, files coming and going (GAPS B12, B22)
/// `--test folderwatch` (-File none). Works in <out>\work and <out>\empty: copies of tests\photos made by the test.
/// 1.x: a folder with nothing to show says "No photos or videos in this folder" (until 1 Dec 2026 2.0 kept the old
/// picture); a file that arrives in an emptied folder is shown; several files deleted at once: the next one that is
/// still there.
pub fn folderwatch(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    use std::path::PathBuf;
    let tlog = |s: &str| util::log(&format!("test folderwatch: {s}"));
    let out = PathBuf::from(util::arg("--out").unwrap_or_else(|| ".".into()));
    let (work, empty) = (out.join("work"), out.join("empty"));
    let photos = PathBuf::from(util::arg("--settings").unwrap_or_default()).parent().and_then(|p| p.parent()).and_then(|p| p.parent()).and_then(|p| p.parent()).map(|p| p.join("photos")).unwrap_or_default();
    let src: Vec<PathBuf> = std::fs::read_dir(&photos).map(|r| r.flatten().map(|e| e.path()).filter(|p| p.extension().map(|e| e.eq_ignore_ascii_case("jpg")).unwrap_or(false)).take(4).collect()).unwrap_or_default();
    let names = ["a.jpg", "b.jpg", "c.jpg", "d.jpg"];
    let mut chk = |what: &str, ok: bool, detail: String| {
        if !ok {
            BAD.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        tlog(&format!("{what}: {} {detail}", if ok { "ok" } else { "FAILED" }));
    };
    let texts = |ui: &crate::ui::Ui| -> Vec<String> { (0..ui.nodes.len()).filter(|&i| ui.alive(i) && ui.nodes[i].shown).filter_map(|i| if let crate::ui::Kind::Label { text, .. } = &ui.nodes[i].kind { Some(text.clone()) } else { None }).collect() };
    match step {
        0 => {
            BAD.store(0, std::sync::atomic::Ordering::Relaxed);
            let _ = std::fs::remove_dir_all(&work);
            let _ = std::fs::remove_dir_all(&empty);
            let _ = std::fs::create_dir_all(&work);
            let _ = std::fs::create_dir_all(&empty);
            for (s, n) in src.iter().zip(names) {
                let _ = std::fs::copy(s, work.join(n));
            }
            tlog(&format!("{} photos copied from {}", src.len(), photos.display()));
            // first a folder with photos, then the empty one: the old picture must go
            v.open(c, &work);
            Some(1.0)
        }
        1 => {
            v.open(c, &empty);
            Some(0.8)
        }
        2 => {
            let t = texts(c.ui);
            chk("an empty folder says so", t.iter().any(|x| x == "No photos or videos in this folder"), String::new());
            chk("the old picture went", v.t_cur_name().is_empty() && v.t_stage_id(c.ui) == 0, format!("(on screen: \"{}\")", v.t_cur_name()));
            grab(v, "folder_empty");
            let _ = std::fs::copy(&src[0], empty.join("arrived.jpg"));
            Some(1.5)
        }
        3 => {
            chk("a file that arrives in the empty folder is shown", v.t_cur_name() == "arrived.jpg", format!("(on screen: \"{}\")", v.t_cur_name()));
            v.open(c, &work.join("b.jpg"));
            Some(1.2)
        }
        4 => {
            // b (on screen) and c deleted at once: d
            let _ = std::fs::remove_file(work.join("b.jpg"));
            let _ = std::fs::remove_file(work.join("c.jpg"));
            Some(1.5)
        }
        5 => {
            chk("b and c deleted at once while b is shown: the next one still there, d", v.t_cur_name() == "d.jpg", format!("(on screen: \"{}\")", v.t_cur_name()));
            let _ = std::fs::remove_file(work.join("d.jpg"));
            Some(1.5)
        }
        6 => {
            chk("the last one deleted: the one before it, a", v.t_cur_name() == "a.jpg", format!("(on screen: \"{}\")", v.t_cur_name()));
            let _ = std::fs::remove_file(work.join("a.jpg"));
            Some(1.5)
        }
        7 => {
            let t = texts(c.ui);
            chk("every file gone: the folder says it is empty", t.iter().any(|x| x == "No photos or videos in this folder") && v.t_cur_name().is_empty(), String::new());
            let _ = std::fs::copy(&src[1], work.join("e.jpg"));
            Some(1.5)
        }
        8 => {
            chk("and a new file in it is shown again", v.t_cur_name() == "e.jpg", format!("(on screen: \"{}\")", v.t_cur_name()));
            let n = BAD.load(std::sync::atomic::Ordering::Relaxed);
            tlog(&format!("folders coming and going: {}", if n == 0 { "ok".to_string() } else { format!("{n} FAILED") }));
            util::log("test folderwatch end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
        _ => Some(1.0),
    }
}


// ---------------------------------------------------------------------- sound tracks (GAPS C8, C10)
/// `--test tracks2` (start on tests\video\h_vp9.webm, the file before i_medal3.mp4 = a Medal clip: mix, game, mic;
/// -Set "soundChoice=2"; -Extra "--tracks <out>\tracks.txt"). Two runs: `--tracks-run 1` (a fresh file) and
/// `--tracks-run 2` (the same file: a new start remembers). 1.x: "Only game / Only mic" heard from the clip's start
/// (until 1 Dec 2026 every clip started on the full mix and jumped once it had been listened to); the layout
/// remembered in tracks.txt; the track button beside the speaker, lit when not everything is heard; "Game and mic".
pub fn tracks2(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let tlog = |s: &str| util::log(&format!("test tracks2: {s}"));
    let run = util::arg("--tracks-run").unwrap_or("1".into());
    let file = std::path::PathBuf::from(util::arg("--tracks").unwrap_or_default());
    let mut chk = |what: &str, ok: bool, detail: String| {
        if !ok {
            BAD.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        tlog(&format!("run {run}: {what}: {} {detail}", if ok { "ok" } else { "FAILED" }));
    };
    match step {
        1 => {
            if !v.t_shown_is_cur() {
                return None;
            }
            BAD.store(0, std::sync::atomic::Ordering::Relaxed);
            if run == "1" {
                // the next file is learnt while this one is on screen
                Some(2.5)
            } else {
                Some(0.2)
            }
        }
        2 => {
            let t = std::fs::read_to_string(&file).unwrap_or_default();
            chk("the Medal clip next door is learnt ahead and written to tracks.txt", t.lines().any(|l| l.contains("i_medal3.mp4") && l.contains("Game") && l.contains("Mic")), format!("({} lines)", t.lines().count()));
            v.t_step(c, 1);
            // right at the switch, before any listening: the chosen track is known
            let ch = v.t_chosen_tracks();
            chk("Only mic is known the moment the clip opens", ch.as_ref().map(|t| t.len() == 1).unwrap_or(false), format!("({ch:?}, {})", v.t_cur_name()));
            Some(1.2)
        }
        3 => {
            let heard = v.t_player().and_then(|p| p.sound_state(|s| s.tracks)).unwrap_or(0);
            chk("the player hears one track (the mic)", heard == 1, format!("({heard} heard)"));
            let b = v.t_tracks_btn(c.ui);
            chk("the track button beside the speaker, lit (not everything is heard)", b == Some((true, true)), format!("({b:?})"));
            if v.s.even_volume {
                // (Even out volume: the neighbours of the first file were measured while it was on screen)
                let j = v.t_cur_path().with_file_name("j_bright.mp4");
                let g = v.t_cur_path().with_file_name("g_hevc10.mp4");
                let known = [&j, &g].iter().filter(|p| crate::loudness::known(p).is_some()).count();
                chk("Even out volume: the neighbours' loudness measured ahead", known >= 1, format!("({known} of 2 neighbours known)"));
            }
            let rows = v.t_track_rows();
            chk("its choices: Game and mic / Only game / Only mic", rows.iter().any(|r| r == "Game and mic") && rows.iter().any(|r| r == "Only game") && rows.iter().any(|r| r == "Only mic"), format!("({rows:?})"));
            v.t_step(c, 1);
            Some(1.0)
        }
        4 => {
            let b = v.t_tracks_btn(c.ui);
            chk("a video with one track: no track button", b.map(|b| !b.0).unwrap_or(true), format!("({b:?}, {})", v.t_cur_name()));
            let n = BAD.load(std::sync::atomic::Ordering::Relaxed);
            tlog(&format!("run {run}: sound tracks: {}", if n == 0 { "ok".to_string() } else { format!("{n} FAILED") }));
            util::log("test tracks2 end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
        _ => Some(1.0),
    }
}


// ---------------------------------------------------------------------- a turn saved into a JPEG without room for the tag (GAPS B6)
/// A file's pixels as it is stored (no orientation applied): (w, h, BGRA, its EXIF orientation or 0).
fn decode_raw(p: &std::path::Path) -> Option<(u32, u32, Vec<u8>, u16)> {
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance};
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let d = wic.CreateDecoderFromFilename(&windows::core::HSTRING::from(p.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnLoad).ok()?;
        let f = d.GetFrame(0).ok()?;
        let mut o = 0u16;
        if let Ok(q) = f.GetMetadataQueryReader() {
            let mut v = windows::Win32::System::Com::StructuredStorage::PROPVARIANT::default();
            if q.GetMetadataByName(windows::core::w!("/app1/ifd/{ushort=274}"), &mut v).is_ok() {
                o = u16::try_from(&v).unwrap_or(0);
            }
        }
        let conv = wic.CreateFormatConverter().ok()?;
        conv.Initialize(&f, &GUID_WICPixelFormat32bppBGRA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let (mut w, mut h) = (0, 0);
        conv.GetSize(&mut w, &mut h).ok()?;
        let mut px = vec![0u8; (w * h * 4) as usize];
        conv.CopyPixels(std::ptr::null(), w * 4, &mut px).ok()?;
        Some((w, h, px, o))
    }
}

/// Which corner is red: "top-left" ... (sampled 12 px in from each corner).
fn red_corner(w: u32, h: u32, px: &[u8]) -> String {
    let at = |x: u32, y: u32| -> (u8, u8, u8) { let i = ((y * w + x) * 4) as usize; (px[i + 2], px[i + 1], px[i]) };
    let red = |c: (u8, u8, u8)| c.0 > 180 && c.1 < 90 && c.2 < 90;
    let mut out = Vec::new();
    for (name, x, y) in [("top-left", 12, 12), ("top-right", w - 13, 12), ("bottom-left", 12, h - 13), ("bottom-right", w - 13, h - 13)] {
        if red(at(x, y)) {
            out.push(name);
        }
    }
    out.join(",")
}

/// `--test turnjpeg` (-File none; -Set "saveRotation=1"). Copies tests\turn (a JPEG without EXIF, one stored mirrored)
/// into <out>\work, turns each right once with "Also save turns into the file", switches away (the turn is saved
/// then) and reads the files back: turned as shown, the orientation tag 1, nothing else of the photo broken.
pub fn turnjpeg(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    use std::path::PathBuf;
    let tlog = |s: &str| util::log(&format!("test turnjpeg: {s}"));
    let out = PathBuf::from(util::arg("--out").unwrap_or_else(|| ".".into()));
    let work = out.join("work");
    let src = PathBuf::from(util::arg("--settings").unwrap_or_default()).parent().and_then(|p| p.parent()).and_then(|p| p.parent()).and_then(|p| p.parent()).map(|p| p.join("turn")).unwrap_or_default();
    let mut chk = |what: &str, ok: bool, detail: String| {
        if !ok {
            BAD.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        tlog(&format!("{what}: {} {detail}", if ok { "ok" } else { "FAILED" }));
    };
    match step {
        0 => {
            BAD.store(0, std::sync::atomic::Ordering::Relaxed);
            let _ = std::fs::remove_dir_all(&work);
            let _ = std::fs::create_dir_all(&work);
            for n in ["a_noexif.jpg", "b_mirrored.jpg"] {
                let _ = std::fs::copy(src.join(n), work.join(n));
            }
            v.open(c, &work.join("a_noexif.jpg"));
            Some(1.0)
        }
        1 => {
            v.t_act(c, "rotate");
            Some(0.6)
        }
        2 => {
            v.t_step(c, 1);
            Some(1.0)
        }
        3 => {
            v.t_act(c, "rotate");
            Some(0.6)
        }
        4 => {
            v.t_step(c, -1);
            Some(1.5)
        }
        _ => {
            for (n, want) in [("a_noexif.jpg", "top-right"), ("b_mirrored.jpg", "bottom-right")] {
                match decode_raw(&work.join(n)) {
                    Some((w, h, px, o)) => {
                        let rc = red_corner(w, h, &px);
                        chk(&format!("{n}: saved turned as it was shown (now {w} x {h}, red {rc}, orientation tag {o})"), (w, h) == (200, 320) && rc == want && o <= 1, format!("(wanted 200 x 320, red {want}, tag 1)"));
                    }
                    None => chk(&format!("{n}: reads back"), false, String::new()),
                }
            }
            let left: Vec<String> = std::fs::read_dir(&work).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".fvturn")).collect()).unwrap_or_default();
            chk("no work files left behind", left.is_empty(), format!("({left:?})"));
            let n = BAD.load(std::sync::atomic::Ordering::Relaxed);
            tlog(&format!("turns saved into JPEGs without room for the tag: {}", if n == 0 { "ok".to_string() } else { format!("{n} FAILED") }));
            util::log("test turnjpeg end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}


// ---------------------------------------------------------------------- a bigger screen (GAPS B16)
/// `--test bigscreen` (start on tests\photos\IMG_1001.jpg, a big photo). 1.x: photos are decoded at screen size. The
/// window starts as if its screen were 800 x 600 (the photo decoded for that), then "moves to a bigger screen": the
/// photo on screen must get a sharper bitmap and the neighbours must be decoded at the new size.
pub fn bigscreen(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let tlog = |s: &str| util::log(&format!("test bigscreen: {s}"));
    match step {
        1 => {
            v.t_set_max_px((800, 600));
            Some(0.3)
        }
        2 => {
            let b = v.t_shown_bitmap();
            tlog(&format!("on the small screen: bitmap {b:?}"));
            // as if maximized on a bigger screen: the window grows (no activation)
            let mut r = windows::Win32::Foundation::RECT::default();
            unsafe {
                let _ = GetWindowRect(HWND(v.t_hwnd() as _), &mut r);
            }
            c.acts.push(Act::SetPos(windows::Win32::Foundation::RECT { left: r.left, top: r.top, right: r.left + 2400, bottom: r.top + 1350 }));
            Some(0.6)
        }
        3 => {
            // then the screen is told (on the real screen: WM_SIZE maximized, WM_EXITSIZEMOVE, WM_DPICHANGED)
            v.t_screen_changed(c, (2560, 1440));
            Some(2.0)
        }
        4 => {
            let b = v.t_shown_bitmap();
            let need = v.t_fit_px(c);
            let ok = b.map(|(w, full, f)| f || w as f32 >= need.min(full as f32) * 0.95).unwrap_or(false);
            tlog(&format!("moved to a bigger screen, the window bigger: the photo on screen gets a bitmap as big as it is shown ({need:.0} px wide): {} ({b:?})", if ok { "ok" } else { "FAILED" }));
            v.t_step(c, 1);
            Some(1.5)
        }
        5 => {
            let b = v.t_shown_bitmap();
            let ok = b.map(|(w, full, _)| w > 800 || w >= full).unwrap_or(false);
            tlog(&format!("the next photo is decoded at the new size: {} ({b:?})", if ok { "ok" } else { "FAILED" }));
            util::log("test bigscreen end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
        _ => Some(1.0),
    }
}


// ---------------------------------------------------------------------- Save as that fails (GAPS B14)
/// `--test saveas` (-Extra "--save-as-to <out>\copy.jpg [--fail-copy <why>]"). 1.x: "Couldn't save" after a failed Save
/// as; until 1 Dec 2026 a failure looked like Cancel. With --fail-copy the copy fails: the note must say so; without,
/// the copy must be there.
pub fn saveas(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let tlog = |s: &str| util::log(&format!("test saveas: {s}"));
    match step {
        1 => {
            v.t_act(c, "saveas");
            Some(1.0)
        }
        2 => {
            let to = std::path::PathBuf::from(util::arg("--save-as-to").unwrap_or_default());
            let t = c.ui.t_toast_text().unwrap_or_default();
            if let Some(why) = util::arg("--fail-copy") {
                let ok = t == format!("Couldn't save: {why}") && !to.exists();
                tlog(&format!("a copy that fails says so: {} (note \"{t}\")", if ok { "ok" } else { "FAILED" }));
            } else {
                let ok = to.exists() && !t.starts_with("Couldn't");
                tlog(&format!("a copy that works is there, no note of failure: {}", if ok { "ok" } else { "FAILED" }));
            }
            util::log("test saveas end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
        _ => Some(1.0),
    }
}


// ---------------------------------------------------------------------- Copy frame turned as shown (GAPS C5)
/// `--test copyframe` (start on tests\flash\a60.mp4, 1920 x 1080). 1.x: "the frame on screen (up to 4K wide, turned
/// as shown)". Copied as it is, then after one turn right (Ctrl+R): 1080 x 1920 (until 1 Dec 2026 the user's turn was
/// left out, and a tall frame was cut down to 2160 high). The test never touches the clipboard (shell::LAST_COPY).
pub fn copyframe(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let tlog = |s: &str| util::log(&format!("test copyframe: {s}"));
    match step {
        1 => {
            if v.t_player().is_none() {
                return None;
            }
            Some(0.8)
        }
        2 => {
            v.t_copy_frame(c);
            let a = *crate::shell::LAST_COPY.lock().unwrap();
            tlog(&format!("as it is: {}x{}: {}", a.0, a.1, if a == (1920, 1080) { "ok" } else { "FAILED" }));
            v.t_act(c, "rotate");
            Some(0.8)
        }
        3 => {
            v.t_copy_frame(c);
            let a = *crate::shell::LAST_COPY.lock().unwrap();
            tlog(&format!("turned right once: {}x{} (as shown, not cut down): {}", a.0, a.1, if a == (1080, 1920) { "ok" } else { "FAILED" }));
            util::log("test copyframe end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
        _ => Some(1.0),
    }
}


// ---------------------------------------------------------------------- the right-click menu's press, the shortcut box (GAPS D5, D6)
/// `--test ctxkey` (-Extra "--strict-context": the test window obeys the press rule as on the screen). 1.x: "a
/// release without a press opens nothing" (until 1 Dec 2026 a showing focus ring let it through); "In a shortcut box:
/// press a key to set it" (it needed a click or Enter first).
pub fn ctxkey(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let tlog = |s: &str| util::log(&format!("test ctxkey: {s}"));
    let hwnd = HWND(v.t_hwnd() as _);
    let screen = |x: f32, y: f32| -> LPARAM {
        let mut p = windows::Win32::Foundation::POINT { x: ((x * c.ui.scale) as i32 + c.ui.origin_px.0), y: ((y * c.ui.scale) as i32 + c.ui.origin_px.1) };
        unsafe {
            let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut p);
        }
        LPARAM((((p.y as i16 as u16 as isize) << 16) | (p.x as i16 as u16 as isize)) as isize)
    };
    let mut chk = |what: &str, ok: bool| {
        if !ok {
            BAD.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        tlog(&format!("{what}: {}", if ok { "ok" } else { "FAILED" }));
    };
    let (cx, cy) = (c.ui.w * 0.4, c.ui.h * 0.45);
    match step {
        1 => {
            BAD.store(0, std::sync::atomic::Ordering::Relaxed);
            c.ui.focus_visible = true;
            // a release (WM_CONTEXTMENU at a point) with no press before it
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_CONTEXTMENU, WPARAM(hwnd.0 as usize), screen(cx, cy));
            }
            Some(0.4)
        }
        2 => {
            chk("a right-button release without a press opens nothing (focus ring showing)", c.ui.open_menu.is_none());
            post(v, c, WM_RBUTTONDOWN, 2, cx, cy);
            // (Windows itself sends WM_CONTEXTMENU when the button comes up)
            post(v, c, WM_RBUTTONUP, 0, cx, cy);
            Some(0.4)
        }
        3 => {
            chk("a press and a release open it", c.ui.open_menu.is_some());
            c.ui.close_menu();
            unsafe {
                let _ = PostMessageW(Some(hwnd), WM_CONTEXTMENU, WPARAM(hwnd.0 as usize), LPARAM(-1));
            }
            Some(0.4)
        }
        4 => {
            chk("the menu key (Shift+F10) opens it", c.ui.open_menu.is_some());
            c.ui.close_menu();
            v.t_act(c, "settings");
            Some(0.4)
        }
        5 => {
            let pages = v.t_settings_pages();
            if let Some(i) = pages.iter().position(|p| *p == "Keyboard") {
                v.t_settings_page(c, i);
            }
            Some(0.6)
        }
        6 => {
            let kb: Vec<Id> = (0..c.ui.nodes.len()).filter(|&i| c.ui.alive(i) && c.ui.nodes[i].shown && matches!(c.ui.nodes[i].kind, crate::ui::Kind::KeyBox { .. })).collect();
            if let Some(&k) = kb.first() {
                c.ui.set_focus(Some(k));
                let on = matches!(c.ui.n(k).kind, crate::ui::Kind::KeyBox { listening: true, .. });
                chk(&format!("a shortcut box listens as soon as it has the focus ({} boxes)", kb.len()), on);
                if let Some(&k2) = kb.get(1) {
                    c.ui.set_focus(Some(k2));
                    let left = matches!(c.ui.n(k).kind, crate::ui::Kind::KeyBox { listening: false, .. });
                    chk("the one it left stops listening", left);
                }
            } else {
                chk("Settings > Keyboard has shortcut boxes", false);
            }
            v.t_close_settings(c);
            Some(0.3)
        }
        _ => {
            let n = BAD.load(std::sync::atomic::Ordering::Relaxed);
            tlog(&format!("right-click and shortcut boxes: {}", if n == 0 { "ok".to_string() } else { format!("{n} FAILED") }));
            util::log("test ctxkey end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}


// ---------------------------------------------------------------------- the grid while shuffling (GAPS D2)
/// `--test gridshuffle` (-File none). <out>\work: 8 copies of one photo (same size, same date: every sort ties).
/// 1.x: "with shuffle on the grid stays in folder order"; until 1 Dec 2026 only "Folder order" did, every other sort
/// started from the shuffled list, so its ties came out shuffled.
pub fn gridshuffle(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    use std::path::PathBuf;
    let tlog = |s: &str| util::log(&format!("test gridshuffle: {s}"));
    let out = PathBuf::from(util::arg("--out").unwrap_or_else(|| ".".into()));
    let work = out.join("work");
    let src = PathBuf::from(util::arg("--settings").unwrap_or_default()).parent().and_then(|p| p.parent()).and_then(|p| p.parent()).and_then(|p| p.parent()).map(|p| p.join("photos").join("IMG_1001.jpg")).unwrap_or_default();
    let names: Vec<String> = (0..8).map(|i| format!("{}.jpg", (b'a' + i as u8) as char)).collect();
    match step {
        0 => {
            BAD.store(0, std::sync::atomic::Ordering::Relaxed);
            let _ = std::fs::remove_dir_all(&work);
            let _ = std::fs::create_dir_all(&work);
            for n in &names {
                let _ = std::fs::copy(&src, work.join(n));
            }
            v.open(c, &work.join("a.jpg"));
            Some(1.2)
        }
        1 => {
            v.t_do(c, "shuffle");
            v.t_act(c, "grid");
            Some(1.2)
        }
        s if (2..=9).contains(&s) => {
            let sort = s - 2;
            v.t_grid_sort(c, sort);
            let got = v.t_grid_order(c.ui);
            // sorts 3 and 5 (oldest, smallest) and 7 (shortest) tie the other way round too: folder order as well
            let ok = got == names;
            if !ok {
                BAD.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
            tlog(&format!("shuffling, sort {sort}: equal files in folder order: {} ({})", if ok { "ok" } else { "FAILED" }, got.join(" ")));
            Some(0.3)
        }
        _ => {
            let n = BAD.load(std::sync::atomic::Ordering::Relaxed);
            tlog(&format!("the grid while shuffling: {}", if n == 0 { "ok".to_string() } else { format!("{n} FAILED") }));
            util::log("test gridshuffle end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}


// ---------------------------------------------------------------------- "All buttons" and 1.x's hide= (GAPS D4)
/// `--test hidereset` (-Set "hide=CopyBtn,MiniBtn"). 1.x's hide= hides those buttons on bars with no line of their
/// own. Reset of the bars (Settings > Buttons "All buttons", the edit mode's Reset) must bring them back (until 1 Dec
/// 2026 they stayed hidden); the edit mode's undo puts the hide= back.
pub fn hidereset(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let tlog = |s: &str| util::log(&format!("test hidereset: {s}"));
    let has = |v: &Viewer, c: &Ctx, n: &str| v.t_bar_buttons(c.ui).contains(n);
    match step {
        1 => {
            tlog(&format!("with hide=CopyBtn,MiniBtn: Copy on a bar {}, Mini player on a bar {}: {}", has(v, c, "Copy"), has(v, c, "Mini player"), if !has(v, c, "Copy") && !has(v, c, "Mini player") { "ok (hidden as in 1.x)" } else { "FAILED" }));
            v.t_edit_start(c);
            Some(0.4)
        }
        2 => {
            // the right-click menu beside the bars, then its Reset row
            let _ = v.t_edit_context(c, c.ui.w * 0.5, c.ui.h * 0.5);
            let picked = v.t_edit_pick(c, "Reset all bars");
            tlog(&format!("the menu beside the bars offers Reset: {}", if picked { "ok" } else { "FAILED" }));
            Some(0.4)
        }
        3 => {
            let ok = has(v, c, "Copy") && has(v, c, "Mini player") && v.s.line("hide").is_none();
            tlog(&format!("Reset brings back the buttons 1.x had hidden: {}", if ok { "ok" } else { "FAILED" }));
            v.t_edit_key_undo(c);
            Some(0.4)
        }
        4 => {
            let ok = !has(v, c, "Copy") && v.s.line("hide") == Some("CopyBtn,MiniBtn");
            tlog(&format!("Ctrl+Z puts 1.x's hide= back: {}", if ok { "ok" } else { "FAILED" }));
            v.t_edit_end(c);
            util::log("test hidereset end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
        _ => Some(1.0),
    }
}


// ---------------------------------------------------------------------- the Custom look's fonts (GAPS E10)
/// `--test fonts` (the Custom look; -Extra "--no-font Comic_Sans_MS" pretends that font is missing). 1.x: the fonts
/// are listed "when installed"; until 1 Dec 2026 2.0 listed all ten.
pub fn fonts(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let tlog = |s: &str| util::log(&format!("test fonts: {s}"));
    match step {
        1 => {
            v.t_set_look(c, "Custom");
            Some(0.8)
        }
        2 => {
            v.t_act(c, "settings");
            Some(0.4)
        }
        3 => {
            let pages = v.t_settings_pages();
            match pages.iter().position(|p| *p == "Custom look") {
                Some(i) => v.t_settings_page(c, i),
                None => tlog(&format!("no Custom look page in {pages:?}")),
            }
            Some(0.6)
        }
        4 => {
            let dd: Vec<Vec<String>> = (0..c.ui.nodes.len()).filter(|&i| c.ui.alive(i)).filter_map(|i| if let crate::ui::Kind::Dropdown { options, .. } = &c.ui.nodes[i].kind { Some(options.clone()) } else { None }).filter(|o| o.iter().any(|x| x == "Inter")).collect();
            match dd.first() {
                Some(list) => {
                    let missing = util::arg("--no-font").map(|n| n.replace('_', " "));
                    let all_there = list.iter().all(|f| crate::text::installed(f));
                    let gone = missing.as_ref().map(|m| !list.contains(m)).unwrap_or(true);
                    tlog(&format!("the font list shows only installed fonts{}: {} ({})", missing.as_ref().map(|m| format!(", not \"{m}\"")).unwrap_or_default(), if all_there && gone && list.len() >= 3 { "ok" } else { "FAILED" }, list.join(", ")));
                }
                None => tlog("no font list found: FAILED"),
            }
            v.t_close_settings(c);
            util::log("test fonts end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
        _ => Some(1.0),
    }
}


// ---------------------------------------------------------------------- notes only with the controls hidden; the name's tip (GAPS C12, B10)
/// `--test notetip` (start on tests\media_long\SnapInsta...mp4, a long name; -Extra "--looks Neutral": a look whose
/// title is a one-line text in a bar). 1.x: "Short notes when a key or the wheel changes something while the
/// controls are hidden"; "full name as a tooltip when shortened".
pub fn notetip(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let tlog = |s: &str| util::log(&format!("test notetip: {s}"));
    let tip = |ui: &crate::ui::Ui| -> Option<String> { (0..ui.nodes.len()).filter(|&i| ui.alive(i) && ui.nodes[i].shown).find_map(|i| if let crate::ui::Kind::Tooltip { text } = &ui.nodes[i].kind { Some(text.clone()) } else { None }) };
    let mut chk = |what: &str, ok: bool, d: String| {
        if !ok {
            BAD.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        tlog(&format!("{what}: {} {d}", if ok { "ok" } else { "FAILED" }));
    };
    match step {
        1 => {
            BAD.store(0, std::sync::atomic::Ordering::Relaxed);
            v.t_set_look(c, "Neutral");
            v.t_bars(c.ui, true);
            Some(0.6)
        }
        2 => {
            let _ = c.ui.t_toast_text();
            v.t_do(c, "repeat");
            let t = c.ui.t_toast_text().unwrap_or_default();
            chk("Repeat with the controls up: no note (the button shows it)", !t.starts_with("Repeat"), format!("(\"{t}\")"));
            v.t_bars(c.ui, false);
            Some(0.6)
        }
        3 => {
            v.t_do(c, "repeat");
            let t = c.ui.t_toast_text().unwrap_or_default();
            chk("Repeat with the controls hidden: a note", t.starts_with("Repeat"), format!("(\"{t}\")"));
            v.t_bars(c.ui, true);
            Some(0.6)
        }
        4 => {
            let t = v.t_title();
            let r = c.ui.n(t).rect;
            let cut = c.ui.label_cut(t);
            chk("the long name is cut short in the bar", cut, format!("({:.0} wide)", r.w));
            // (straight to the UI: a hidden test window hears "the pointer left" at once, the real pointer is elsewhere)
            c.ui.mouse_move(r.cx(), r.cy());
            Some(1.2)
        }
        5 => {
            let name = v.t_cur_name();
            let got = tip(c.ui);
            chk("pointing at it shows the whole name", got.as_deref() == Some(name.as_str()), format!("({got:?})"));
            c.ui.mouse_move(c.ui.w * 0.5, c.ui.h * 0.5);
            v.t_step(c, -1); // a shorter name
            Some(1.0)
        }
        6 => {
            let t = v.t_title();
            let r = c.ui.n(t).rect;
            c.ui.mouse_move(r.cx() + 1.0, r.cy());
            Some(1.2)
        }
        7 => {
            let t = v.t_title();
            let got = tip(c.ui);
            chk("a name that fits: no tip", c.ui.label_cut(t) || got.is_none(), format!("({}: {got:?})", v.t_cur_name()));
            let n = BAD.load(std::sync::atomic::Ordering::Relaxed);
            tlog(&format!("notes and the name's tip: {}", if n == 0 { "ok".to_string() } else { format!("{n} FAILED") }));
            util::log("test notetip end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
        _ => Some(1.0),
    }
}


// ---------------------------------------------------------------------- "Stop slideshow" (GAPS A10)
/// `--test stopslide` (tests\photos; -Extra "--looks Neutral": a look with a Slideshow button on its bar). 1.x: while
/// a slideshow runs its button turns into "Stop slideshow"; the "..." menu's row too.
pub fn stopslide(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let tlog = |s: &str| util::log(&format!("test stopslide: {s}"));
    let names = |ui: &crate::ui::Ui| -> Vec<String> { (0..ui.nodes.len()).filter(|&i| ui.alive(i) && matches!(ui.nodes[i].kind, crate::ui::Kind::Button { .. })).map(|i| ui.nodes[i].name.clone()).collect() };
    match step {
        1 => {
            v.t_set_look(c, "Neutral");
            Some(0.6)
        }
        2 => {
            let before = names(c.ui).iter().any(|n| n == "Slideshow");
            v.t_toggle_slideshow(c);
            MP.lock().unwrap().0 = if before { 1.0 } else { 0.0 };
            Some(0.6)
        }
        3 => {
            let had = MP.lock().unwrap().0 > 0.5;
            let n = names(c.ui);
            let ok = had && n.iter().any(|x| x == "Stop slideshow") && !n.iter().any(|x| x == "Slideshow");
            tlog(&format!("while it runs the button says Stop slideshow: {}", if ok { "ok" } else { "FAILED" }));
            v.t_act(c, "more");
            let rows = v.t_open_menu_rows(c.ui);
            let ok2 = rows.iter().any(|r| r.contains("Stop slideshow"));
            tlog(&format!("the \"...\" menu's row too: {} ({})", if ok2 { "ok" } else { "FAILED" }, rows.iter().filter(|r| r.contains("lideshow")).cloned().collect::<Vec<_>>().join(", ")));
            c.ui.close_menu();
            v.t_toggle_slideshow(c);
            Some(0.8)
        }
        4 => {
            let n = names(c.ui);
            let ok = n.iter().any(|x| x == "Slideshow") && !n.iter().any(|x| x == "Stop slideshow");
            tlog(&format!("stopped: Slideshow again: {}", if ok { "ok" } else { "FAILED" }));
            util::log("test stopslide end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
        _ => Some(1.0),
    }
}


// ---------------------------------------------------------------------- Frosted over black, the Glass slider (round 5 items 2 and 3)
/// `--test glassslider` (start on tests\mixed\m_photo_panorama.jpg: a wide picture with black above and below it).
/// The user, 30 Nov 2026: Frosted showed strong blue-to-orange bands over plain black (the glass took colours from the
/// picture's edge, far away), light parts were hard to read, the window pills went flat grey. Then one Glass slider from
/// clear to frosted, live, in every look, old settings mapped to its ends.
pub fn glass(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let tlog = |s: &str| util::log(&format!("test glassslider: {s}"));
    let mut chk = |what: &str, ok: bool, d: String| {
        if !ok {
            BAD.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        tlog(&format!("{what}: {} {d}", if ok { "ok" } else { "FAILED" }));
    };
    // the strongest colour (max - min channel) in a box of the window's picture, and its mean brightness
    let probe = |v: &Viewer, x0: f32, y0: f32, x1: f32, y1: f32| -> (u8, f32) {
        let Some((px, w, h)) = util::grab_pixels(HWND(v.t_hwnd() as _)) else { return (255, -1.0) };
        let (w, h) = (w as usize, h as usize);
        let (mut sat, mut sum, mut n) = (0u8, 0f32, 0f32);
        for y in ((y0 * h as f32) as usize)..((y1 * h as f32) as usize).min(h) {
            for x in ((x0 * w as f32) as usize)..((x1 * w as f32) as usize).min(w) {
                let i = (y * w + x) * 4;
                let (b, g, r) = (px[i], px[i + 1], px[i + 2]);
                sat = sat.max(r.max(g).max(b) - r.min(g).min(b));
                sum += (r as f32 + g as f32 + b as f32) / 3.0;
                n += 1.0;
            }
        }
        (sat, sum / n.max(1.0))
    };
    match step {
        1 => {
            BAD.store(0, std::sync::atomic::Ordering::Relaxed);
            // old settings: Clear / Frosted are the slider's two ends
            let a = crate::settings::Settings::parse("haloFrosted=1\r\n").glass;
            let b = crate::settings::Settings::parse("haloFrosted=0\r\n").glass;
            let g = crate::settings::Settings::parse("haloFrosted=1\r\nglass=35\r\n").glass;
            chk("old settings: Frosted = 100, Clear = 0, a glass= line wins", a == 1.0 && b == 0.0 && (g - 0.35).abs() < 0.001, format!("({a} {b} {g})"));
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
            let ok = v.t_glass_slider(c, 100.0);
            chk("the Glass slider is on Appearance and takes a value", ok && (c.ui.theme.frost - 1.0).abs() < 0.001, format!("(frost {})", c.ui.theme.frost));
            Some(1.0)
        }
        4 => {
            // Settings over the black band above the panorama: no colour in its side list (top left)
            let (sat, br) = probe(v, 0.01, 0.10, 0.22, 0.26);
            chk("fully frosted Settings over black: no colour bands in the side list", sat < 28, format!("(strongest colour {sat}, brightness {br:.0})"));
            // the side list over the bright band: as dim as the rest of the page (its glass drew the picture again)
            let (sat2, br2) = probe(v, 0.12, 0.52, 0.27, 0.60);
            chk("the side list over the bright picture is dimmed like the page", sat2 < 130 && br2 < 80.0, format!("(strongest colour {sat2}, brightness {br2:.0})"));
            grab(v, "glass_settings_frosted");
            let saved = crate::settings::all_text();
            chk("the slider's value is saved once it rests (glass=100)", saved.lines().any(|l| l.trim() == "glass=100"), String::new());
            v.t_close_settings(c);
            Some(0.6)
        }
        5 => {
            v.t_act(c, "more");
            Some(0.6)
        }
        6 => {
            // the "..." menu over the black band (it opens at the top left): calm, no colour
            let m = c.ui.open_menu.map(|m| c.ui.n(m).rect);
            if let Some(r) = m {
                let (ww, hh) = (c.ui.w, c.ui.h);
                let (sat, br) = probe(v, (r.x + r.w * 0.7) / ww, (r.y + 6.0) / hh, (r.r() - 6.0) / ww, (r.y + r.h * 0.25) / hh);
                chk("fully frosted \"...\" menu over black: no colour bands", sat < 28, format!("(strongest colour {sat}, brightness {br:.0})"));
            } else {
                chk("the \"...\" menu opened", false, String::new());
            }
            grab(v, "glass_menu_frosted");
            c.ui.close_menu();
            Some(0.4)
        }
        7..=14 => {
            // every look: the slider is on its Appearance page
            let looks = ["Halo", "Ink", "Glass", "Photos", "Clean", "Midnight", "Neutral", "Custom"];
            let look = looks[(step - 7) as usize];
            v.t_set_look(c, look);
            v.t_act(c, "settings");
            let pages = v.t_settings_pages();
            if let Some(i) = pages.iter().position(|p| *p == "Appearance") {
                v.t_settings_page(c, i);
            }
            let ok = v.t_glass_slider(c, 60.0);
            chk(&format!("{look}: the Glass slider is there and works"), ok && (c.ui.theme.frost - 0.6).abs() < 0.001, String::new());
            v.t_close_settings(c);
            Some(0.5)
        }
        _ => {
            let n = BAD.load(std::sync::atomic::Ordering::Relaxed);
            tlog(&format!("glass: {}", if n == 0 { "ok".to_string() } else { format!("{n} FAILED") }));
            util::log("test glassslider end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}


// ---------------------------------------------------------------------- the video's place to the pixel (round 5 item 4)
/// `--test vplace`: the video's place (player::place_for) for pictures that fill a stage but for a fraction of a
/// pixel, as in the mini player (it has the video's shape, rounded): both edges must touch the stage's edges. Then the
/// mixed folder's videos in the mini player: the gap at the left and at the right of the picture must be equal.
pub fn vplace(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    use crate::util::Rect;
    let tlog = |s: &str| util::log(&format!("test vplace: {s}"));
    match step {
        1 => {
            let mut bad = 0;
            for (i, (dx, dw, dy, dh)) in [(0.5, 479.0, 0.0, 360.0), (0.25, 479.5, 0.0, 270.0), (0.0, 480.0, 0.45, 134.1), (0.75, 478.5, 0.3, 359.4)].iter().enumerate() {
                let stage = Rect::new(0.0, 0.0, 480.0, if i == 2 { 135.0 } else if i == 1 { 270.0 } else { 360.0 });
                let dst = Rect::new(*dx, *dy, *dw, *dh);
                let p = crate::player::place_for(dst, 0.0, 0.0, stage, 1.0);
                let ok = p.map(|p| p.x == 0.0 && p.y == 0.0 && p.w as f32 == stage.w && p.h as f32 == stage.h).unwrap_or(false);
                if !ok {
                    bad += 1;
                }
                tlog(&format!("a picture {dw} x {dh} at {dx},{dy} in a {} x {} stage: placed {:?}: {}", stage.w, stage.h, p.map(|p| (p.x, p.y, p.w, p.h)), if ok { "ok" } else { "FAILED" }));
            }
            // a picture with real bars keeps them, evenly
            let p = crate::player::place_for(Rect::new(60.0, 0.0, 360.0, 360.0), 0.0, 0.0, Rect::new(0.0, 0.0, 480.0, 360.0), 1.0);
            let ok = p.map(|p| p.x == 60.0 && p.w == 360).unwrap_or(false);
            tlog(&format!("a square video in a 4:3 stage keeps its bars: {}", if ok && bad == 0 { "ok" } else { "FAILED" }));
            util::log("test vplace end");
            c.acts.push(Act::Close);
            let _ = v;
            Some(10.0)
        }
        _ => Some(1.0),
    }
}


// ---------------------------------------------------------------------- the REAL wheel over the mini player (round 5 item 1, real screen)
/// `--test wheelreal --show` (Bash tool = the real screen; tests\visible-wheel.sh; start on tests\mixed\
/// b_video_wide_16x9.mp4, -Set "pinned=1"). The user, 30 Nov 2026: scrolling fast through videos in the mini player let
/// some wheel turns through to the window behind it (their chat scrolled), and switching in the mini player was not as
/// instant as in the normal window. A sheet that counts the wheel turns it gets lies behind the window; the REAL wheel
/// (SendInput) turns over our own window only (WindowFromPoint is checked before every turn; nothing is sent otherwise):
/// first in the normal window, then in the mini player, in runs of fast turns with pauses between them (so the mini
/// player reshapes). Every turn that reaches the sheet is a leak: there must be none. The switch times (wheel -> the new
/// picture handed to the screen) are compared, normal window against mini player.
static WHEEL_SHEET: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
struct WR {
    sheet: isize,
    sent: u32,
    skipped: u32,
    phase: u32,
    n: u32,
    files0: String,
    normal: Vec<f64>,
}
static WRS: Mutex<Option<WR>> = Mutex::new(None);

unsafe fn wheel_sheet(around: RECT) -> isize {
    unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> windows::Win32::Foundation::LRESULT {
        if m == WM_MOUSEWHEEL || m == WM_MOUSEHWHEEL {
            WHEEL_SHEET.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return windows::Win32::Foundation::LRESULT(0);
        }
        if m == WM_MOUSEACTIVATE {
            return windows::Win32::Foundation::LRESULT(3); // MA_NOACTIVATE
        }
        unsafe { DefWindowProcW(h, m, w, l) }
    }
    unsafe {
        let inst = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default();
        let brush = windows::Win32::Graphics::Gdi::CreateSolidBrush(windows::Win32::Foundation::COLORREF(0x00303030));
        let wc = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst.into(), lpszClassName: windows::core::w!("FastViewer2WheelSheet"), hbrBackground: brush, ..Default::default() };
        RegisterClassW(&wc);
        let b = CreateWindowExW(WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE, windows::core::w!("FastViewer2WheelSheet"), windows::core::w!(""), WS_POPUP, around.left, around.top, around.right - around.left, around.bottom - around.top, None, None, Some(inst.into()), None).unwrap_or_default();
        let _ = ShowWindow(b, SW_SHOWNOACTIVATE);
        b.0 as isize
    }
}

/// One real wheel notch at the pointer, only if the pointer is on our window (or the cover that lies on it).
unsafe fn real_notch(hwnd: HWND, down: bool) -> bool {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    unsafe {
        let mut p = windows::Win32::Foundation::POINT::default();
        let _ = GetCursorPos(&mut p);
        let under = WindowFromPoint(p);
        let root = GetAncestor(under, GA_ROOT);
        let mut cls = [0u16; 64];
        let n = GetClassNameW(root, &mut cls);
        let name = String::from_utf16_lossy(&cls[..n.max(0) as usize]);
        if root != hwnd && name != "FastViewer2Cover" {
            return false;
        }
        let i = INPUT { r#type: INPUT_MOUSE, Anonymous: INPUT_0 { mi: MOUSEINPUT { dx: 0, dy: 0, mouseData: if down { (-120i32) as u32 } else { 120 }, dwFlags: MOUSEEVENTF_WHEEL, time: 0, dwExtraInfo: 0 } } };
        SendInput(&[i], std::mem::size_of::<INPUT>() as i32) == 1
    }
}

pub fn wheelreal(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let tlog = |s: &str| util::log(&format!("test wheelreal: {s}"));
    let hwnd = HWND(v.t_hwnd() as _);
    let center = |hwnd: HWND| unsafe {
        let mut r = RECT::default();
        let _ = GetWindowRect(hwnd, &mut r);
        let (bw, _) = crate::window::border_size(hwnd);
        // the middle of the picture, a little above (away from the time bar at the bottom)
        ((r.left + r.right) / 2, r.top + (r.bottom - r.top - bw) * 2 / 5)
    };
    const TURNS: u32 = 48;
    if step == 1 {
        if !v.t_shown_is_cur() {
            return None;
        }
        let mut r = RECT::default();
        unsafe {
            let _ = GetWindowRect(hwnd, &mut r);
        }
        let around = RECT { left: r.left - 400, top: r.top - 300, right: r.right + 400, bottom: r.bottom + 300 };
        let sheet = unsafe { wheel_sheet(around) };
        unsafe {
            // behind our window
            let _ = SetWindowPos(HWND(sheet as _), Some(hwnd), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
        }
        WHEEL_SHEET.store(0, std::sync::atomic::Ordering::Relaxed);
        *WRS.lock().unwrap() = Some(WR { sheet, sent: 0, skipped: 0, phase: 0, n: 0, files0: v.t_cur_name(), normal: Vec::new() });
        let (x, y) = center(hwnd);
        unsafe {
            let _ = SetCursorPos(x, y);
        }
        v.switch_ms.clear();
        tlog("a sheet that counts wheel turns lies behind the window; the real wheel turns over our window only");
        return Some(0.6);
    }
    let mut g = WRS.lock().unwrap();
    let st = g.as_mut().unwrap();
    // phase 0: the normal window; 1: entering the mini player; 2: the mini player; 3: done
    match st.phase {
        0 | 2 => {
            if st.n >= TURNS {
                if st.phase == 0 {
                    st.normal = v.switch_ms.clone();
                    st.phase = 1;
                    st.n = 0;
                    v.t_act(c, "mini");
                    return Some(1.2);
                }
                st.phase = 3;
                return Some(1.0);
            }
            // runs of 6 fast turns (40 ms apart), then a rest of 0.5 s: the mini player reshapes in the rests
            let ok = unsafe { real_notch(hwnd, (st.n / 12) % 2 == 0) };
            if ok { st.sent += 1 } else { st.skipped += 1 }
            st.n += 1;
            Some(if st.n % 6 == 0 { 0.5 } else { 0.04 })
        }
        1 => {
            // (the mini player's window is square and the picture lies at its bottom right; the rest lets the mouse
            // through: a point that is on wide and tall pictures alike; 22 Dec 2026)
            let (x, y) = unsafe {
                let mut r = RECT::default();
                let _ = GetWindowRect(hwnd, &mut r);
                let side = (r.right - r.left).min(r.bottom - r.top);
                (r.right - side * 2 / 5, r.bottom - side * 3 / 10)
            };
            unsafe {
                let _ = SetCursorPos(x, y);
            }
            v.switch_ms.clear();
            st.phase = 2;
            Some(0.6)
        }
        _ => {
            let leaks = WHEEL_SHEET.load(std::sync::atomic::Ordering::Relaxed);
            let stat = |m: &[f64]| -> String {
                let mut m = m.to_vec();
                m.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
                if m.is_empty() { return "none".into() }
                format!("n={} median={:.2} ms p90={:.2} ms max={:.2} ms", m.len(), m[m.len() / 2], m[(m.len() * 9 / 10).min(m.len() - 1)], m[m.len() - 1])
            };
            tlog(&format!("real wheel turns sent {} (skipped {}: the pointer was not on our window)", st.sent, st.skipped));
            tlog(&format!("wheel turns that reached the window behind: {leaks}: {}", if leaks == 0 && st.sent > 60 { "ok" } else { "FAILED" }));
            tlog(&format!("switch times, normal window: {}", stat(&st.normal)));
            tlog(&format!("switch times, mini player: {}", stat(&v.switch_ms)));
            let _ = &st.files0;
            unsafe {
                let _ = DestroyWindow(HWND(st.sheet as _));
            }
            util::log("test wheelreal end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}


// ---------------------------------------------------------------------- the tray (GAPS E3)
/// `--test tray` (-File none; -Extra "--recent <file>"). 1.x: the icon goes when a window opens; Quit quits; double-
/// click reopens the last file; a handed-over window comes to the front. The icon, Quit and the front are the
/// process's and Windows' own: here the rules behind them (`app::tray_wanted`, `app::tray_target`) are checked; the
/// rest is for the real screen.
pub fn tray(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let tlog = |s: &str| util::log(&format!("test tray: {s}"));
    let rec = util::arg("--recent").unwrap_or_default();
    let mut bad = 0;
    let mut chk = |what: &str, ok: bool| {
        if !ok {
            bad += 1;
        }
        tlog(&format!("{what}: {}", if ok { "ok" } else { "FAILED" }));
    };
    chk("no window open, ready in the background: the icon shows", crate::app::tray_wanted(0, true, false));
    chk("a window open: no icon", !crate::app::tray_wanted(1, true, false));
    chk("quitting: no icon (the process ends)", !crate::app::tray_wanted(0, true, true));
    chk("\"Stay ready\" off: no icon", !crate::app::tray_wanted(0, false, false));
    let root = std::path::PathBuf::from(util::arg("--settings").unwrap_or_default()).parent().and_then(|p| p.parent()).and_then(|p| p.parent()).and_then(|p| p.parent()).map(|p| p.to_path_buf()).unwrap_or_default();
    let last = root.join("mixed").join("k_photo_tall.jpg");
    let _ = std::fs::write(&rec, format!("{}\r\n{}\r\n", root.join("mixed").join("gone.jpg").display(), last.display()));
    chk("double-click reopens the last file that is still there", crate::app::tray_target().as_deref() == Some(last.as_path()));
    let _ = std::fs::write(&rec, "");
    chk("nothing opened yet: the welcome screen", crate::app::tray_target().is_none());
    tlog(&format!("the tray's rules: {}", if bad == 0 { "ok".to_string() } else { format!("{bad} FAILED") }));
    let _ = (v, step);
    util::log("test tray end");
    c.acts.push(Act::Close);
    Some(10.0)
}
