// `--test ops --ops-file <file>`: a small script driver, first made for the early release audit (FastViewer2-audit,
// 11 Dec 2026), taken over in phase 4d chat 2 for the audit's fix tests (tests\ops\*.ops, tests\ops\check.ps1).
// Hidden, silent. It adds no behaviour to the app: every line calls what a key, the wheel or a button calls, then logs
// the state. One op per line:
//   expect <key> <op> <value> : checks a value of the state line (key=value); op: == != < <= > >= ~ (contains)
//      !~ (doesn't contain); value "mark" = the value saved by `mark <key>`. Logs "expect ok" or "expect FAILED".
//   ready | vready | wait <s> | log <text> | end
//   do <action id> | key <vk hex> [shift] [ctrl] | act <name> | step <n> | go <part of a name> | look <name>
//   vol <0..2> | speed <x> | speedwheel <n> | seek <s> | seekend <s before the end> | repeat 0|1 | play | press down|up
//   wheel slider|speaker|stage|seek|skipb|skipf <notches> | bars 0|1 | mouse move|down|up <fx> <fy>
//   settings | closesettings | page <n> | shot <name> | grab <name> | button left|right <shown name>
//   monkey <seed> <count> <ms between> : random safe actions (no dialogs, no clipboard, no deleting, no saving)
// Person ops (agent users round, 18 Dec 2026): what a person does, POSTED like the real mouse and keyboard (the same
// path a real press takes; nothing laid out by the test), at pixel points of the window's picture as `grab` saves it
// (the mini player: its picture box):
//   tap x y | dbl x y | rtap x y | pdown x y | pmove x y | pup x y | drag x1 y1 x2 y2 [steps] | scroll x y <notches>
//   leave | press <key>  (esc enter space tab left right up down home end pgup pgdn del back f1..f12 a..z 0..9 plus
//   minus comma period lbracket rbracket backslash; "ctrl+t", "shift+left": with Ctrl/Shift the viewer's key handler
//   is called, as posted keys can't hold Ctrl) | type <text> | whatsat x y | pick <path> (the next Open window's file)
// `--ops-live`: when the ops run out the file is read again (a driver appends steps); after `--ops-idle <s>` (600)
// without a new step the run ends.
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::sync::Mutex;

static OPS: Mutex<Vec<String>> = Mutex::new(Vec::new());
static MONKEY: Mutex<(u64, u32, u32)> = Mutex::new((0, 0, 0));
static MARK: Mutex<f64> = Mutex::new(0.0);
static IDX: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
/// `--ops-live`: when the last step ran (an idle run ends by itself).
static LAST_OP: Mutex<Option<std::time::Instant>> = Mutex::new(None);
/// when the next op was due, and how late the last one ran ("lag": the window was held up, READINESS S9)
#[allow(clippy::type_complexity)]
static VMARK: std::sync::Mutex<Option<(std::time::Instant, (u64, u64, u64, u64, f64, f64, u64))>> = std::sync::Mutex::new(None);
static NEXT_AT: Mutex<Option<std::time::Instant>> = Mutex::new(None);
static LAG: Mutex<f64> = Mutex::new(0.0);
/// A person op holds the left button down (moves carry MK_LBUTTON).
static HELD: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
/// `pdown` holds the button until `pup` (the real mouse's button is up all the while).
pub fn held_down() -> bool {
    HELD.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn hold(on: bool) {
    HELD.store(on, std::sync::atomic::Ordering::Relaxed);
}

fn log(s: &str) {
    util::log(&format!("test ops: {s}"));
}

fn rng(seed: &mut u64) -> u64 {
    *seed ^= *seed >> 12;
    *seed ^= *seed << 25;
    *seed ^= *seed >> 27;
    seed.wrapping_mul(0x2545_F491_4F6C_DD1D)
}

/// Everything a step could have changed, on one line.
fn state(v: &Viewer, c: &Ctx) -> String {
    let p = v.t_player().map(|p| format!("pos={:.3} dur={:.3} playing={} ended={} ready={} err={:?}", p.position(), p.duration(), p.playing(), p.ended(), p.ready(), p.error())).unwrap_or_else(|| "no player".into());
    let ed = format!(
        "trim={:?} crop={:?} job={:?} card={:?} dialog={:?} subed={:?} dropring={} fix={:?} jam={:?} beta={:?} holdpill={} submenu={} menumore={} songfits={} overlap={} tip={:?} gpu={}",
        v.t_trim(),
        v.t_crop().map(|k| (k.0, k.1)),
        v.t_job(),
        v.t_card_text(c),
        if v.t_dialog_open() { v.t_dialog_text(c.ui) } else { String::new() },
        v.t_subed(c.ui),
        v.t_drop_ring(c.ui),
        v.t_fix(),
        v.t_jam(),
        v.t_beta_card(c.ui).map(|r| r.iter().map(|(i, on)| format!("{i}:{}", if *on { 1 } else { 0 })).collect::<Vec<_>>().join(",")),
        c.ui.find_shown(fvlang::t("bar.speedHold"), 1.0).is_some(),
        c.ui.sub_menu.is_some_and(|m| c.ui.alive(m)),
        { let (u, d) = c.ui.open_menu_more(); format!("{}{}", if u > 0.5 { "up" } else { "" }, if d > 0.5 { "down" } else { "" }) },
        v.t_song_fits(c.ui).map(|b| b.to_string()).unwrap_or_else(|| "-".into()),
        v.t_covers(c.ui),
        c.ui.t_tip_text().unwrap_or_default(),
        format!("{}{}", c.gfx.stats.recoveries.load(std::sync::atomic::Ordering::Relaxed), if c.gfx.stats.failing.load(std::sync::atomic::Ordering::Relaxed) { "/failing" } else { "/ok" }) + if crate::gfx::WARP.load(std::sync::atomic::Ordering::Relaxed) { "/warp" } else { "" }
    );
    format!(
        "{} | file={} look={} {} | muted={} speedNow={:.3} | {p} | loop={:?} | zoomText={:?} | toast={:?} | mini={} full={} settings={} info={} slide={} shuffle={} rot={} failed={} failstale={} builds={} names={} | ws={:.0}MB peak={:.0} lag={:.2} | {ed}",
        format!("{} {} {}", v.t_feel(c.ui), format!("{} {} {}", crate::vtest_two::state(v, c), v.t_inside(c.ui), format!("{} {} {} {}", v.t_subplay(), v.t_subs_at(c.ui), v.t_mini_at(c.ui), v.t_peek(c.ui))), v.t_practice(c.ui)),
        v.t_cur_name().replace(' ', "_"),
        v.t_look(),
        v.t_wheel_state(c),
        v.t_muted(),
        v.t_speed_now(),
        v.t_player().and_then(|p| p.t_looping()),
        v.t_zoom_text(c.ui),
        c.ui.t_toast_text(),
        v.t_mini(),
        v.t_fullscreen(),
        v.t_settings_open(),
        v.t_info_open(),
        v.t_slide(),
        v.t_shuffle(),
        v.t_rotation(),
        v.t_failed(),
        v.t_failed_stale(),
        crate::viewer::settings_builds(),
        v.t_names(8).join(","),
        util::private_ws_mb(),
        util::peak_private_mb(),
        *LAG.lock().unwrap()
    )
}

/// The value of `key=` in a state line: up to the next space for numbers and words, up to the next " | " for
/// quoted or bracketed values (card texts, toasts).
fn field<'a>(st: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("{key}=");
    let mut from = 0;
    let at = loop {
        let i = st[from..].find(&pat)? + from;
        if i == 0 || matches!(st.as_bytes()[i - 1], b' ' | b'(' | b',') {
            break i + pat.len();
        }
        from = i + 1;
    };
    let rest = &st[at..];
    let end = if rest.starts_with(|ch: char| ch == '"' || ch == 'S' || ch == '[' || ch == '(') { rest.find(" | ").unwrap_or(rest.len()) } else { rest.find(' ').unwrap_or(rest.len()) };
    Some(rest[..end].trim_end_matches(','))
}

const SAFE: &[&str] = &[
    "next", "previous", "first", "last", "shuffle", "grid", "strip", "play", "skipBack", "skipForward", "back5", "forward5", "frameBack", "frameForward", "loopA", "loopB", "loopStop", "repeat", "stats", "volumeUp", "volumeDown", "mute",
    "speedDown", "speedUp", "speedNormal", "trim", "crop", "subtitles", "editSubs", "words", "rotate", "rotateLeft", "zoomIn", "zoomOut", "fit", "actualSize", "fullscreen", "mini", "slideshow", "info", "settings", "next", "previous", "next", "previous", "play",
];

fn spot(v: &Viewer, c: &mut Ctx, what: &str) -> Option<(f32, f32)> {
    c.ui.layout();
    match what {
        "slider" => v.t_vol_spots(c.ui).1,
        "speaker" => v.t_vol_spots(c.ui).0,
        "seek" => v.t_seek_rect(c.ui).map(|r| (r.cx(), r.cy())),
        "skipb" => v.t_skip_btns(c.ui).first().map(|b| (b.0.cx(), b.0.cy())),
        "skipf" => v.t_skip_btns(c.ui).get(1).map(|b| (b.0.cx(), b.0.cy())),
        _ => {
            let r = c.ui.n(v.t_stage()).rect;
            Some((r.cx(), r.y + r.h * 0.3))
        }
    }
}

/// `allbuttons`: the buttons still to click (id, name, own action, x, y), how many went wrong, the run's label, and
/// what the last click asked for.
struct Each {
    list: Vec<(crate::ui::Id, String, String, f32, f32)>,
    i: usize,
    bad: u32,
    label: String,
}
static EACH: Mutex<Option<Each>> = Mutex::new(None);

/// `allswitches [skip words...]`: every switch on every Settings page clicked like a mouse (posted, or the real mouse on
/// visible runs) on and back off. After each click: the switch shows the new state (also after its page was built
/// again), the setting changed in the window AND in the saved files; after the second click the switch is back.
/// (16 Dec 2026: the arrow switches on Settings > Buttons didn't react when 1.x's hide= hid the arrows.)
struct Sweep {
    page: usize,
    k: usize,
    phase: u8,
    name: String,
    was_on: bool,
    texts: (String, String),
    after: (String, String),
    ok: u32,
    bad: u32,
    skip: Vec<String>,
    skipped: Vec<String>,
    /// "page / name" of every switch clicked or skipped; the one being clicked (its unique name on the page)
    done: Vec<String>,
    sname: String,
}
static SWEEP: Mutex<Option<Sweep>> = Mutex::new(None);

/// The open page's switches named so each name is unique (a repeated name gets " #2", " #3"...).
fn named_switches(v: &Viewer, c: &Ctx) -> Vec<(String, bool, bool, crate::util::Rect)> {
    let mut seen: Vec<String> = Vec::new();
    v.t_page_switches(c.ui)
        .into_iter()
        .map(|(_, n, on, en, r)| {
            let k = seen.iter().filter(|x| **x == n).count();
            seen.push(n.clone());
            (if k == 0 { n } else { format!("{n} #{}", k + 1) }, on, en, r)
        })
        .collect()
}

/// A switch of the open page (by its unique name) brought into view: (on, enabled, centre).
fn switch_in_view(v: &mut Viewer, c: &mut Ctx, name: &str) -> Option<(bool, bool, f32, f32)> {
    if c.ui.layout_dirty {
        c.ui.layout();
    }
    let (_, _, _, r) = named_switches(v, c).into_iter().find(|x| x.0 == name)?;
    if let Some((view, off)) = v.t_settings_view(c.ui) {
        if r.y < view.y + 40.0 || r.b() > view.b() - 40.0 {
            v.t_settings_scroll(c, off + (r.cy() - view.cy()));
            c.ui.layout();
        }
    }
    let (_, on, en, r) = named_switches(v, c).into_iter().find(|x| x.0 == name)?;
    Some((on, en, r.cx(), r.cy()))
}

fn sweep_step(v: &mut Viewer, c: &mut Ctx) -> Option<f64> {
    let mut g = SWEEP.lock().unwrap();
    let sw = g.as_mut()?;
    let pages = v.t_settings_pages().len();
    loop {
        match sw.phase {
            // the next switch: go to its page, bring it into view, click it
            0 => {
                if sw.page >= pages {
                    log(&format!("allswitches: {} ok, {} FAILED; skipped: {:?}", sw.ok, sw.bad, sw.skipped));
                    *g = None;
                    return Some(0.2);
                }
                if sw.k == 0 {
                    v.t_settings_go(c, sw.page);
                    c.ui.layout();
                }
                let page_name = v.t_settings_pages()[sw.page];
                let next = named_switches(v, c).into_iter().map(|x| x.0).find(|n| !sw.done.contains(&format!("{page_name} / {n}")));
                let Some((on, en, x, y)) = next.as_ref().and_then(|n| switch_in_view(v, c, n)) else {
                    sw.page += 1;
                    sw.k = 0;
                    continue;
                };
                let name = next.unwrap_or_default();
                sw.k += 1;
                let label = format!("{page_name} / {name}");
                sw.done.push(label.clone());
                sw.sname = name.clone();
                if !en || sw.skip.iter().any(|w| label.to_lowercase().contains(&w.to_lowercase())) {
                    sw.skipped.push(format!("{label}{}", if en { "" } else { " (off: not available)" }));
                    continue;
                }
                sw.name = label;
                sw.was_on = on;
                sw.texts = v.t_settings_texts();
                let how = press_at(c, x, y);
                log(&format!("allswitches: \"{}\" was {} {how}", sw.name, if on { "on" } else { "off" }));
                sw.phase = 1;
                return Some(0.5);
            }
            // after the first click: switched, kept after the page is built again, the setting changed and saved
            1 | 2 => {
                v.t_events(c);
                let first = sw.phase == 1;
                let now = switch_in_view(v, c, &sw.sname.clone());
                // the page built again from the settings: what a switch shows must come from them
                v.t_settings_page(c, sw.page);
                c.ui.layout();
                let rebuilt = switch_in_view(v, c, &sw.sname.clone());
                let texts = v.t_settings_texts();
                let want = if first { !sw.was_on } else { sw.was_on };
                let (on_now, on_rebuilt) = (now.as_ref().map(|x| x.0), rebuilt.as_ref().map(|x| x.0));
                let (changed, saved) = if first { (texts.0 != sw.texts.0, texts.1 != sw.texts.1) } else { (texts.0 != sw.after.0, texts.1 != sw.after.1) };
                let fine = on_now == Some(want) && on_rebuilt == Some(want) && changed && saved;
                let what = format!("allswitches \"{}\" {} : shows {on_now:?}, after a rebuild {on_rebuilt:?} (want {want}), setting changed {changed}, saved {saved}", sw.name, if first { "click 1" } else { "click 2" });
                if fine {
                    log(&format!("expect ok : {what}"));
                } else {
                    sw.bad += 1;
                    log(&format!("expect FAILED : {what}"));
                }
                if first {
                    sw.after = texts;
                    // click it again (back)
                    match switch_in_view(v, c, &sw.sname.clone()) {
                        Some((_, _, x, y)) => {
                            press_at(c, x, y);
                            sw.phase = 2;
                            return Some(0.5);
                        }
                        None => {
                            sw.bad += 1;
                            log(&format!("expect FAILED : allswitches \"{}\" : gone after the click", sw.name));
                        }
                    }
                } else if fine {
                    sw.ok += 1;
                }
                sw.phase = 0;
                return Some(0.1);
            }
            _ => return None,
        }
    }
}
static EACH_ON: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static SEEN: Mutex<Vec<String>> = Mutex::new(Vec::new());
/// An `allbuttons` run is clicking: actions are only noted (viewer.rs act), never done.
pub fn each_running() -> bool {
    EACH_ON.load(std::sync::atomic::Ordering::Relaxed)
}
pub fn note_act(a: &str) {
    SEEN.lock().unwrap().push(a.into());
}

/// A click at a point inside the window (logical units): posted, or with the REAL mouse on visible runs.
fn press_at(c: &mut Ctx, x: f32, y: f32) -> String {
    let mut rc = windows::Win32::Foundation::RECT::default();
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(c.hwnd, &mut rc);
    }
    let s = c.ui.scale; let _ = rc;
    let lp = windows::Win32::Foundation::LPARAM((((y * s) as isize + c.ui.origin_px.1 as isize & 0xffff) << 16) | ((x * s) as isize + c.ui.origin_px.0 as isize & 0xffff));
    use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE};
    if real_pointer() {
        let (sx, sy) = screen_pt(c, x * s, y * s);
        let on = window_at(c, sx, sy);
        use windows::Win32::UI::Input::KeyboardAndMouse::{MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSE_EVENT_FLAGS};
        crate::vtest_behind::mouse(sx, sy, MOUSE_EVENT_FLAGS(0));
        std::thread::sleep(std::time::Duration::from_millis(60));
        crate::vtest_behind::mouse(sx, sy, MOUSEEVENTF_LEFTDOWN);
        crate::vtest_behind::mouse(sx, sy, MOUSEEVENTF_LEFTUP);
        format!("real click at {sx},{sy} on {on}")
    } else {
        unsafe {
            let _ = PostMessageW(Some(c.hwnd), WM_MOUSEMOVE, windows::Win32::Foundation::WPARAM(0), lp);
            let _ = PostMessageW(Some(c.hwnd), WM_LBUTTONDOWN, windows::Win32::Foundation::WPARAM(1), lp);
            let _ = PostMessageW(Some(c.hwnd), WM_LBUTTONUP, windows::Win32::Foundation::WPARAM(0), lp);
        }
        format!("posted click at {x:.0},{y:.0}")
    }
}

/// An `endclick` ran: the window should be closing by itself.
static ENDCLICK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    if step == 1 {
        let f = util::arg("--ops-file").unwrap_or_default();
        let t = std::fs::read_to_string(&f).unwrap_or_default();
        *OPS.lock().unwrap() = t.lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
        log(&format!("{} ops from {f}", OPS.lock().unwrap().len()));
        return Some(0.1);
    }
    // an allswitches run in progress
    if SWEEP.lock().unwrap().is_some() {
        if let Some(d) = sweep_step(v, c) {
            return Some(d);
        }
    }
    // an allbuttons run in progress: what the last click asked for, then the next button
    {
        let mut g = EACH.lock().unwrap();
        if let Some(e) = g.as_mut() {
            if e.i > 0 {
                let (_, name, own, _, _) = &e.list[e.i - 1];
                let seen = std::mem::take(&mut *SEEN.lock().unwrap());
                if !seen.is_empty() && seen.iter().all(|a| a == own) {
                    log(&format!("expect ok : allbuttons {} : \"{name}\" ran {own}", e.label));
                } else {
                    e.bad += 1;
                    log(&format!("expect FAILED : allbuttons {} : \"{name}\" ran {seen:?}, its own action is {own}", e.label));
                }
            }
            if e.i < e.list.len() {
                let (id, name, own, x, y) = e.list[e.i].clone();
                e.i += 1;
                drop(g);
                if c.ui.layout_dirty {
                    c.ui.layout();
                }
                SEEN.lock().unwrap().clear();
                let how = press_at(c, x, y);
                log(&format!("allbuttons: \"{name}\" ({own}, id {id}) {how}"));
                return Some(0.35);
            }
            log(&format!("allbuttons {} : {} buttons, {} wrong, window {:.0}x{:.0}", e.label, e.list.len(), e.bad, c.ui.w, c.ui.h));
            *g = None;
            EACH_ON.store(false, std::sync::atomic::Ordering::Relaxed);
        }
    }
    // a monkey run in progress: one random action per step
    {
        let mut m = MONKEY.lock().unwrap();
        if m.1 > 0 {
            let (mut seed, left, ms) = *m;
            let r = rng(&mut seed);
            *m = (seed, left - 1, ms);
            drop(m);
            let k = (r % 100) as u32;
            let what = if k < 80 {
                let id = SAFE[(r >> 8) as usize % SAFE.len()];
                let did = v.t_do(c, id);
                format!("do {id} ({did})")
            } else if k < 90 {
                let n = if (r >> 9) & 1 == 0 { 1.0 } else { -1.0 };
                let (fx, fy) = (((r >> 16) % 1000) as f32 / 1000.0, ((r >> 28) % 1000) as f32 / 1000.0);
                let (x, y) = (c.ui.w * fx, c.ui.h * fy);
                v.t_wheel(c, x, y, n);
                format!("wheel {n} at {fx:.2},{fy:.2}")
            } else if k < 96 {
                // (never Enter: in the trim bar and the crop frame it saves, which would open a real save window)
                let vk = [0x1Bu16, 0x1B, 0x20, 0x26, 0x09, 0x25, 0x27, 0x28][(r >> 8) as usize % 8];
                let did = v.t_key(c, vk, false, false);
                format!("key {vk:#x} ({did})")
            } else {
                let (fx, fy) = (((r >> 16) % 1000) as f32 / 1000.0, ((r >> 28) % 1000) as f32 / 1000.0);
                c.ui.mouse_move(c.ui.w * fx, c.ui.h * fy);
                format!("move {fx:.2},{fy:.2}")
            };
            v.t_events(c);
            if left % 50 == 1 || util::flag("--ops-verbose") {
                log(&format!("monkey {left}: {what} => {}", state(v, c)));
            }
            return Some(ms as f64 / 1000.0);
        }
    }
    let i = IDX.load(std::sync::atomic::Ordering::Relaxed);
    let op = OPS.lock().unwrap().get(i).cloned();
    let Some(op) = op else {
        if util::flag("--ops-live") {
            let f = util::arg("--ops-file").unwrap_or_default();
            let list: Vec<String> = std::fs::read_to_string(&f).unwrap_or_default().lines().map(|l| l.trim().to_string()).filter(|l| !l.is_empty() && !l.starts_with('#')).collect();
            if list.len() > i {
                *OPS.lock().unwrap() = list;
                return Some(0.02);
            }
            let idle = util::arg("--ops-idle").and_then(|t| t.parse::<f64>().ok()).unwrap_or(600.0);
            let since = LAST_OP.lock().unwrap().get_or_insert_with(std::time::Instant::now).elapsed().as_secs_f64();
            if since < idle {
                return Some(0.1);
            }
            log(&format!("live: no new step for {idle:.0} s: the run ends"));
        }
        if ENDCLICK.load(std::sync::atomic::Ordering::Relaxed) {
            log("expect FAILED : the window stayed open 3 s after endclick");
        }
        log("end of ops");
        util::log("test ops end");
        c.acts.push(Act::Close);
        return Some(10.0);
    };
    let mut it = op.split_whitespace();
    let cmd = it.next().unwrap_or("");
    let rest: Vec<&str> = it.collect();
    let num = |k: usize, d: f64| rest.get(k).and_then(|s| s.parse::<f64>().ok()).unwrap_or(d);
    let mut wait = 0.12;
    let mut note = String::new();
    *LAST_OP.lock().unwrap() = Some(std::time::Instant::now());
    if let Some(due) = NEXT_AT.lock().unwrap().take() {
        *LAG.lock().unwrap() = due.elapsed().as_secs_f64();
    }
    if !matches!(cmd, "ready" | "vready") {
        IDX.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    match cmd {
        "ready" => {
            if !(v.t_shown_is_cur() && !v.t_listing() && crate::images::pending() == 0) {
                return None;
            }
            IDX.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        "vready" => {
            if !v.t_player().map(|p| p.ready()).unwrap_or(false) {
                return None;
            }
            IDX.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        "wait" => wait = num(0, 0.5),
        // `vmark` starts counting, `vcount <name>` tells what the playing video did since
        "vmark" => {
            if let Some(p) = v.t_player() {
                *VMARK.lock().unwrap() = Some((std::time::Instant::now(), p.stats()));
            }
        }
        "vcount" => {
            if let (Some(p), Some((t, a))) = (v.t_player(), VMARK.lock().unwrap().take()) {
                let (b, s) = (p.stats(), t.elapsed().as_secs_f64());
                note = format!("vcount {}: shown {:.1}/s skipped {} late {}", rest.first().unwrap_or(&""), (b.0 - a.0) as f64 / s, b.1 - a.1, b.2 - a.2);
            }
        }
        // ptrace: from now on every refresh of the playing video is kept; pcount <name> [uneven allowed]: how many
        // refreshes each picture stayed (only the two nearest numbers are even)
        "ptrace" => *crate::player::TRACE.lock().unwrap() = Some(Vec::new()),
        "pcount" => {
            let (ok, t) = crate::vtest_pace::picks(v.t_player().map(|p| p.fps()).unwrap_or(0.0), num(1, 0.0));
            note = format!("expect {} : {} {t}", if ok { "ok" } else { "FAILED" }, rest.first().unwrap_or(&""));
        }
        "log" => {}
        // `pointq`: a pointer on its way (a step every 40 ms)
        "pointq" => {
            wait = 0.04;
            note = person(v, c, cmd, &rest);
        }
        "end" => {
            util::log("test ops end");
            c.acts.push(Act::Close);
            return Some(10.0);
        }
        "do" => note = format!("did={}", v.t_do(c, rest.first().copied().unwrap_or(""))),
        "key" => {
            let vk = u16::from_str_radix(rest.first().copied().unwrap_or("0").trim_start_matches("0x"), 16).unwrap_or(0);
            note = format!("took={}", v.t_key(c, vk, rest.contains(&"shift"), rest.contains(&"ctrl")));
        }
        // realkey <vk hex>: a key press posted to the window (WM_KEYDOWN / UP: menus and text boxes get it as typed)
        "realkey" => {
            let vk = usize::from_str_radix(rest.first().copied().unwrap_or("0").trim_start_matches("0x"), 16).unwrap_or(0);
            use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_KEYDOWN, WM_KEYUP};
            if real_pointer() {
                use windows::Win32::UI::Input::KeyboardAndMouse::*;
                let k = |f: KEYBD_EVENT_FLAGS| INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VIRTUAL_KEY(vk as u16), wScan: 0, dwFlags: f, time: 0, dwExtraInfo: 0 } } };
                unsafe {
                    SendInput(&[k(KEYBD_EVENT_FLAGS(0)), k(KEYEVENTF_KEYUP)], std::mem::size_of::<INPUT>() as i32);
                }
            } else {
                unsafe {
                    let _ = PostMessageW(Some(c.hwnd), WM_KEYDOWN, windows::Win32::Foundation::WPARAM(vk), windows::Win32::Foundation::LPARAM(1));
                    let _ = PostMessageW(Some(c.hwnd), WM_KEYUP, windows::Win32::Foundation::WPARAM(vk), windows::Win32::Foundation::LPARAM(0xC000_0001u32 as isize));
                }
            }
        }
        "act" => v.t_act(c, rest.first().copied().unwrap_or("")),
        "step" => v.t_step(c, num(0, 1.0) as i32),
        "go" => {
            let want = rest.join(" ");
            for _ in 0..v.t_files() {
                if v.t_cur_name().contains(&want) {
                    break;
                }
                v.t_step(c, 1);
            }
        }
        // the first-start card for a beta's settings: open it, switch one row on, answer (0 later, 1 done)
        "betacard" => v.t_beta_card_open(c),
        // the "Resumed at" card as if the video went on from that second; a message ("toast Some words")
        // wordon / wordclick <word>: a word of the subtitles pointed at / its card opened
        "wordon" | "wordclick" => note = if v.t_words_on(c, &rest.join(" "), cmd == "wordclick") { "word ok".into() } else { "NO SPOT for that word".into() },
        "resumecard" => v.t_resume_card(c.ui, num(0, 60.0)),
        "toast" => c.ui.toast(&rest.join(" "), '\u{E946}'),
        // the graphics card goes away (gfx::FAKE_LOST): the next frame fails as a removed card's do; `devicelost
        // quiet` draws nothing now (lost while asleep: found by `sleepwake`, Windows' "back from sleep")
        "devicelost" => {
            crate::gfx::FAKE_LOST.store(true, std::sync::atomic::Ordering::Relaxed);
            if rest.first() == Some(&"slow") {
                crate::gfx::FAKE_SLOW.store(true, std::sync::atomic::Ordering::Relaxed);
            }
            // (`devicelost nocard <s>`: and no card can be had for that long, as while a driver is being updated)
            if rest.first() == Some(&"nocard") {
                crate::gfx::FAKE_NO_CARD.store((crate::util::since_start_ms() + num(1, 3.0) as f64 * 1000.0).to_bits(), std::sync::atomic::Ordering::Relaxed);
            }
            if rest.first() != Some(&"quiet") {
                c.ui.base_dirty = true;
            }
            note = "the graphics card is gone".into();
        }
        // swap chain resizes fail until `resizefail off` (READINESS B3: the back buffer let go, then the old size)
        "resizefail" => {
            let on = rest.first() != Some(&"off");
            crate::gfx::FAKE_RESIZE_FAIL.store(on, std::sync::atomic::Ordering::Relaxed);
            c.ui.base_dirty = true;
            note = format!("resizes fail: {on}");
        }
        "sleepwake" => {
            let h = c.hwnd;
            c.acts.push(Act::Call(Box::new(move |_| unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(h), windows::Win32::UI::WindowsAndMessaging::WM_POWERBROADCAST, windows::Win32::Foundation::WPARAM(windows::Win32::UI::WindowsAndMessaging::PBT_APMRESUMEAUTOMATIC as usize), windows::Win32::Foundation::LPARAM(0));
            })));
            note = "back from sleep (posted)".into();
        }
        // the pointer onto a row of the open menu, straight into the UI (a posted move in a hidden window is
        // followed by Windows' "left the window", which stops tips; the real-mouse batch checks it for real)
        "hoverrow" => {
            let label = rest.join(" ");
            note = match c.ui.t_sub_row(&label).or_else(|| c.ui.t_menu_row(&label)) {
                Some((x, y)) => {
                    c.ui.mouse_move(x, y - 4.0);
                    c.ui.mouse_move(x, y);
                    format!("pointer on the row {label:?}")
                }
                None => format!("NO ROW {label:?}"),
            };
        }
        // practice (viewer_practice.rs): open it, pick the right / a wrong one of the four, move the clock on by
        // days, wait until the scene stands still (or there is none)
        "prac" => match rest.first().copied().unwrap_or("open") {
            "open" => v.t_practice_open(c),
            "right" => v.t_practice_choose(c, true),
            "wrong" => v.t_practice_choose(c, false),
            "days" => Viewer::t_practice_ahead(num(1, 1.0) as i64),
            "lost" => v.t_practice_lost(c),
            // the mouse on the scene (0..1 of its picture): prac point x y | press x y | wheel n x y; the wheel over a
            // control of its bar: prac wheelon n <name>; the mouse out of the window: prac away
            "point" => v.t_practice_mouse(c, num(1, 0.5) as f32, num(2, 0.4) as f32, 0.0),
            "wheel" => v.t_practice_mouse(c, num(2, 0.5) as f32, num(3, 0.4) as f32, num(1, 1.0) as f32),
            "press" => match v.t_practice_at(c.ui, num(1, 0.5) as f32, num(2, 0.4) as f32) {
                Some((x, y)) => note = press_at(c, x, y),
                None => note = "NO SPOT".into(),
            },
            "wheelon" => {
                if !v.t_practice_wheel_on(c, &rest[2.min(rest.len())..].join(" "), num(1, 1.0) as f32) {
                    note = "NO SPOT".into();
                }
            }
            "away" => v.t_practice_away(c),
            _ => note = "NO SPOT (prac what?)".into(),
        },
        "pracwait" => {
            let st = v.t_practice(c.ui);
            if st.contains("pscene=Wait") || st.contains("pscene=On") && (st.contains("ppos=-1") || st.contains("preplay=false")) {
                IDX.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
                return Some(0.1);
            }
        }
        "playable" => v.t_make_playable(c),
        "smoothmake" => v.t_smooth_make(c, num(0, 2.0) as u32),
        "addonget" => v.t_addon_get(c),
        "addon" => note = format!("addon offer={:?} busy={}", v.t_addon_offer(), v.t_addon_busy()),
        // a step (its crossfade waits a frame) and a file opened by path in the same moment (READINESS S3)
        "stepopen" => {
            v.t_step(c, 1);
            // (a name alone: beside the current file)
            let p = std::path::PathBuf::from(rest.join(" "));
            let p = if p.is_relative() { v.t_cur_path().parent().map(|d| d.join(&p)).unwrap_or(p) } else { p };
            v.t_open(c, &p);
        }
        "xfade" => note = format!("xfade shot={:?} pending={}", c.ui.shot, v.t_pending_go()),
        "swaps" => note = format!("swaps={:?}", c.ui.icon_swap.iter().map(|(i, g, a)| (*i, *g as u32, a.peek())).collect::<Vec<_>>()),
        "ringinfo" => note = format!("ringinfo={}", v.t_ring_info(c.ui)),
        "inforows" => {
            v.t_events(c);
            note = format!("inforows={}", v.t_info_rows(c.ui));
        }
        // drag <enter|leave|drop> <file>: Explorer's drag over the window through its OLE drop target
        "drag" if matches!(rest.first().copied(), Some("enter") | Some("leave") | Some("drop")) => {
            let what = rest.first().copied().unwrap_or("enter");
            let f = rest[1.min(rest.len())..].join(" ");
            note = format!("drag={}", crate::droptarget::t_drag(std::path::Path::new(&f), what));
        }
        "goback" => note = format!("goback={}", v.t_go_back(c)),
        "betaon" => {
            let want = rest.join(" ");
            let ids = v.t_beta_card_id();
            let row = v.t_beta_card(c.ui).and_then(|rows| rows.iter().position(|(it, _)| *it == want));
            match (ids, row) {
                (Some((_, sw)), Some(i)) => {
                    c.ui.activate(sw[i]);
                    v.t_events(c);
                }
                _ => note = format!("NO ROW {want}"),
            }
        }
        "betaanswer" => {
            let n = num(0, 1.0) as usize;
            match c.ui.modal.as_ref().and_then(|m| m.buttons.get(n).copied()) {
                Some(b) => {
                    c.ui.activate(b);
                    v.t_events(c);
                }
                None => note = "NO CARD BUTTON".into(),
            }
        }
        // the sound's device is pulled out / files dropped on the window (names with | between them)
        "soundgone" => crate::sound::TEST_GONE.store(1, std::sync::atomic::Ordering::Relaxed),
        "dropfiles" => {
            let l = rest.join(" ");
            v.t_dropped(c, l.split('|').map(|s| std::path::PathBuf::from(s.trim())).collect());
        }
        // the pointer over the time bar at a share of its length; the clipboard's words
        "bartime" => {
            c.ui.ensure_layout();
            match v.t_bar_point(c.ui, num(0, 0.5) as f32) {
                Some((x, y)) => c.ui.mouse_move(x, y),
                None => note = "NO TIME BAR".into(),
            }
        }
        "clip" => note = format!("clip={}", crate::textbox::clipboard_get().unwrap_or_default()),
        "look" => v.t_set_look(c, rest.first().copied().unwrap_or("Halo")),
        "lang" => v.t_set_language(c, rest.first().copied().unwrap_or("auto")),
        "vol" => v.t_volume(c, num(0, 1.0) as f32, false),
        "speed" => v.t_speed(c, num(0, 1.0)),
        "speedwheel" => v.t_speed_wheel(c, num(0, 1.0) as f32),
        "seek" => v.t_seek(num(0, 0.0)),
        // (a jump as the keys and the time bar make one: the subtitles and labels follow, also while paused)
        "jump" => v.t_jump(c, num(0, 0.0)),
        "seekend" => {
            let d = v.t_player().map(|p| p.duration()).unwrap_or(0.0);
            v.t_seek(d - num(0, 0.0));
        }
        "repeat" => v.t_repeat(c, num(0, 1.0) > 0.5),
        "play" => v.t_toggle_play(c),
        // playing / paused whatever it was
        "playon" | "pause" => {
            let on = v.t_player().map(|p| p.playing()).unwrap_or(false);
            if on != (cmd == "playon") {
                v.t_toggle_play(c);
            }
        }
        "press" if matches!(rest.first().copied(), Some("down") | Some("up")) => v.t_press(c, rest.first().copied() == Some("down")),
        "bars" => v.t_bars(c.ui, num(0, 1.0) > 0.5),
        "wheel" => {
            let w = rest.first().copied().unwrap_or("stage");
            match spot(v, c, w) {
                Some((x, y)) => v.t_wheel(c, x, y, num(1, 1.0) as f32),
                None => note = format!("NO SPOT for {w}"),
            }
        }
        "mouse" => {
            let (x, y) = (c.ui.w * num(1, 0.5) as f32, c.ui.h * num(2, 0.5) as f32);
            match rest.first().copied().unwrap_or("move") {
                "down" => {
                    let _ = c.ui.mouse_down(x, y);
                }
                "up" => {
                    let _ = c.ui.mouse_up(x, y);
                }
                _ => {
                    let _ = c.ui.mouse_move(x, y);
                }
            }
        }
        // click <shown name>: a REAL click (WM_LBUTTONDOWN / UP posted to the window, so it goes the way the mouse's
        // does) at the centre of the first shown node with that name; logs what the point hits, Windows' hit kind
        // there (a caption drags the window instead of clicking), and any dialog lock. `uistate`: the same, no click.
        // (12 Dec: Settings stopped taking clicks on the user's screen while every hidden test passed)
        // canclick <shown name>: expect a click at its centre to reach it (no dialog lock, nothing on top, not a
        // window-drag area): what a real click on Done / the close button needs
        "canclick" => {
            let name = rest.join(" ");
            if c.ui.layout_dirty {
                c.ui.layout();
            }
            let (ok, why) = match c.ui.find_shown(&name, 0.5) {
                None => {
                    // (which node hides it: the first not-shown one on the way up)
                    let mut why = "not shown".to_string();
                    if let Some(i) = (0..c.ui.nodes_len()).find(|&i| c.ui.alive(i) && c.ui.n(i).name == name) {
                        let mut at = Some(i);
                        while let Some(p) = at {
                            if !c.ui.n(p).shown {
                                why = format!("not shown: node {p} {:?} is hidden (the named node is {i}; {})", c.ui.n(p).name, v.t_welcome_ids());
                                break;
                            }
                            at = c.ui.n(p).parent;
                        }
                    }
                    (false, why)
                }
                Some((x, y)) => {
                    let h = c.ui.hit(x, y);
                    let target = (0..c.ui.nodes_len()).find(|&i| c.ui.alive(i) && c.ui.n(i).name == name && c.ui.shown_all(i));
                    let inside = match (h, target) {
                        (Some(h), Some(t)) => h == t || c.ui.inside(h, t),
                        _ => false,
                    };
                    let kind = c.ui.hit_kind(x, y);
                    let what = h.map(|h| format!("\"{}\" ({:?}, alive {})", c.ui.n(h).name, h, c.ui.alive(h))).unwrap_or_else(|| "nothing".into());
                    // on the real screen: the window there must be ours (not a cover, a popup, another app)
                    let (on_ours, at) = if real_pointer() {
                        let mut rc = windows::Win32::Foundation::RECT::default();
                        unsafe {
                            let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(c.hwnd, &mut rc);
                        }
                        let s = c.ui.scale; let _ = rc;
                        let (sx, sy) = screen_pt(c, x * s, y * s);
                        let w = window_at(c, sx, sy);
                        (w == "ours", format!(", on screen {w}"))
                    } else {
                        (true, String::new())
                    };
                    (inside && on_ours && !matches!(kind, crate::ui::HitKind::Caption) && c.ui.modal.is_none(), format!("hits {what}, kind {kind:?}, dialog {}{at}", c.ui.modal.is_some()))
                }
            };
            log(&format!("expect {} : canclick {name} ({why})", if ok { "ok" } else { "FAILED" }));
        }
        // clickat <fx> <shown name>: the same at a fraction of its width (an option of a segmented choice)
        // rebuildclick <shown name>: Settings rebuilt and, in the same moment, a click on that control (the press
        // meets the page before any frame laid it out)
        // endclick <shown name>: the run ends with this click (the window's own close button): the window must close
        // by itself, or run-ops reports a timeout
        // hover <shown name>: only the pointer moved onto it (a hand on its way to a button: faded bars come back)
        "click" | "clickat" | "uistate" | "rebuildclick" | "endclick" | "hover" => {
            let (fx, name) = if cmd == "clickat" { (num(0, 0.5) as f32, rest[1.min(rest.len())..].join(" ")) } else { (0.5, rest.join(" ")) };
            if c.ui.layout_dirty {
                c.ui.layout();
            }
            let modal = c.ui.modal.as_ref().map(|m| format!("dialog(card alive {}, dim alive {})", c.ui.alive(m.card), c.ui.alive(m.dim))).unwrap_or_else(|| "no dialog".into());
            let mut info = format!("{modal}, captured {:?}, menu {:?}", c.ui.captured.map(|i| c.ui.n(i).name.clone()), c.ui.open_menu);
            if cmd != "uistate" {
                match c.ui.find_shown(&name, fx) {
                    Some((x, y)) => {
                        let h = c.ui.hit(x, y);
                        let what = h.map(|h| format!("{:?} \"{}\" alive {}", h, c.ui.n(h).name, c.ui.alive(h))).unwrap_or_else(|| "nothing".into());
                        info += &format!(" | at {x:.0},{y:.0} hits {what}, kind {:?}", c.ui.hit_kind(x, y));
                        let mut rc = windows::Win32::Foundation::RECT::default();
                        unsafe {
                            let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(c.hwnd, &mut rc);
                        }
                        let s = c.ui.scale; let _ = rc;
                        if cmd == "endclick" {
                            util::log(&format!("test ops end: by a click on {name}"));
                            ENDCLICK.store(true, std::sync::atomic::Ordering::Relaxed);
                            wait = 3.0;
                        }
                        if cmd == "rebuildclick" {
                            v.t_rebuild_settings(c);
                            info += &format!(" | rebuilt, layout pending {}", c.ui.layout_dirty);
                        }
                        let lp = windows::Win32::Foundation::LPARAM((((y * s) as isize + c.ui.origin_px.1 as isize & 0xffff) << 16) | ((x * s) as isize + c.ui.origin_px.0 as isize & 0xffff));
                        use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEMOVE};
                        if real_pointer() {
                            // the REAL mouse (visible runs only): moved there, then a press and a release through Windows
                            let (sx, sy) = screen_pt(c, x * s, y * s);
                            info += &format!(" | real {} at {sx},{sy} on {}", if cmd == "hover" { "move" } else { "click" }, window_at(c, sx, sy));
                            use windows::Win32::UI::Input::KeyboardAndMouse::{MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, MOUSE_EVENT_FLAGS};
                            crate::vtest_behind::mouse(sx, sy, MOUSE_EVENT_FLAGS(0));
                            if cmd != "hover" {
                                std::thread::sleep(std::time::Duration::from_millis(60));
                                crate::vtest_behind::mouse(sx, sy, MOUSEEVENTF_LEFTDOWN);
                                crate::vtest_behind::mouse(sx, sy, MOUSEEVENTF_LEFTUP);
                            }
                        } else if cmd == "hover" {
                            unsafe {
                                let _ = PostMessageW(Some(c.hwnd), WM_MOUSEMOVE, windows::Win32::Foundation::WPARAM(0), lp);
                            }
                        } else {
                            unsafe {
                                let _ = PostMessageW(Some(c.hwnd), WM_MOUSEMOVE, windows::Win32::Foundation::WPARAM(0), lp);
                                let _ = PostMessageW(Some(c.hwnd), WM_LBUTTONDOWN, windows::Win32::Foundation::WPARAM(1), lp);
                                let _ = PostMessageW(Some(c.hwnd), WM_LBUTTONUP, windows::Win32::Foundation::WPARAM(0), lp);
                            }
                        }
                    }
                    None => note = format!("NO SPOT for {name}"),
                }
            }
            note = if note.is_empty() { info } else { format!("{note} | {info}") };
        }
        // button <right|left> <name>: a click (or right-click) on a bar button found by its shown name
        "button" => {
            let right = rest.first().copied() == Some("right");
            let name = rest[1.min(rest.len())..].join(" ");
            v.t_bars(c.ui, true);
            if c.ui.layout_dirty {
                c.ui.layout();
            }
            match v.t_button_rect(c.ui, &name) {
                Some(r) => {
                    let (x, y) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
                    let _ = c.ui.mouse_move(x, y);
                    if right {
                        c.ui.context(Some((x, y)));
                    } else {
                        let _ = c.ui.mouse_down(x, y);
                        c.ui.mouse_up(x, y);
                    }
                    v.t_events(c);
                }
                None => note = format!("NO SPOT for button {name}"),
            }
        }
        "trimset" => v.t_trim_set(c, num(0, 0.0), num(1, 1.0)),
        "trimclick" => note = format!("clicked={}", v.t_trim_click(c, &rest.join(" "))),
        "trimreplace" => v.t_trim_replace_confirm(c),
        "job" => note = format!("job={:?}", v.t_job()),
        "card" => note = format!("card={}", v.t_card_text(c)),
        "cropset" => v.t_crop_set(c, [num(0, 0.0), num(1, 0.0), num(2, 1.0), num(3, 1.0)], num(4, 0.0) as usize),
        "cropclick" => note = format!("clicked={}", v.t_crop_click(c, &rest.join(" "))),
        "cropsave" => v.t_crop_save(c, num(0, 0.0) > 0.5),
        // the real mouse path of the crop frame, in DIPs: croppress x y | cropdrag x y | croprelease | cropparts
        "croppress" => note = format!("pressed={}", v.t_crop_press(c, num(0, 0.0) as f32, num(1, 0.0) as f32)),
        "cropdrag" => v.t_crop_drag(c, num(0, 0.0) as f32, num(1, 0.0) as f32),
        "croprelease" => v.t_crop_release(c),
        "cropparts" => {
            c.ui.layout();
            note = format!(
                "parts={:?} zone={:?}",
                v.t_crop_parts(c.ui).map(|(f, g)| (format!("frame {:.0},{:.0} {:.0}x{:.0}", f.x, f.y, f.w, f.h), g.iter().map(|r| format!("{:.0},{:.0}", r.cx(), r.cy())).collect::<Vec<_>>())),
                v.t_crop_zone(c.ui, num(0, 0.0) as f32, num(1, 0.0) as f32)
            );
        }
        "names" => note = format!("files={} {:?}", v.t_files(), v.t_names(40)),
        // `movewin <dx> <dy> [steps]`: the window moved by Windows, a step every 8 ms, and let go
        "max" => c.acts.push(Act::MaxRestore),
        "movewin" => v.t_move_window(num(0, 0.0) as i32, num(1, 0.0) as i32, num(2, 12.0) as i32),
        "rightcheck" => note = v.t_right_check(c.ui),
        "menutext" => note = format!("menu={:?}", v.t_open_menu_rows(c.ui)),
        "closemenu" => c.ui.close_menu(),
        // the video menu as text, the sizes of its "Send to Discord" with their tips, and one of them chosen (0 = the
        // subtitles switch)
        "vmenu" => note = format!("vmenu={}", v.t_menu_text(c.ui, "video")),
        "discordrows" => note = format!("discordrows={}", v.t_discord_rows()),
        "discordpick" => note = format!("discordpick={}", v.t_discord_pick(c, num(0, 20.0) as u32)),
        "context" => v.t_context(c),
        "settings" => v.t_act(c, "settings"),
        "closesettings" => v.t_close_settings(c),
        "page" => v.t_settings_page(c, num(0, 0.0) as usize),
        "shot" => crate::vtest::shot(c, rest.first().copied().unwrap_or("shot")),
        // Arrange the bars (final release check): editstart | editend | editmenu (the first bar's right-click menu; its
        // rows in the note) | editpanel (on to that bar's Buttons panel)
        "editstart" => v.t_edit_start(c),
        "editend" => v.t_edit_end(c),
        "editmenu" | "editpanel" => {
            c.ui.layout();
            match v.t_pills(c.ui).first().map(|p| p.1) {
                Some(r) => {
                    v.t_edit_context(c, r.cx(), r.cy());
                    note = format!("menu={:?}", v.t_open_menu_text(c.ui));
                    if cmd == "editpanel" {
                        note = format!("picked={}", v.t_edit_pick(c, fvlang::t("edit.buttons")));
                    }
                }
                None => note = "NO BAR".into(),
            }
        }
        // menuhas <words> | menulacks <words>: the open menu's text holds / doesn't hold these words (`_` = space)
        "menuhas" | "menulacks" => {
            let words = rest.join(" ").replace('_', " ");
            let text = v.t_open_menu_text(c.ui);
            let ok = !text.is_empty() && text.contains(&words) == (cmd == "menuhas");
            log(&format!("expect {} : {cmd} {words} (menu: {text})", if ok { "ok" } else { "FAILED" }));
        }
        // nolint <KINDS> [words...]: the checker must find nothing of these kinds (CUT,SPILL,OFF,OVERLAP,OUTSIDE,
        // SQUEEZED,COVERED; `ANY` = all) on screen now; with words: only findings whose line holds them (`_` = space).
        // Cut file names and paths don't count (they are cut by design; the whole name is in the tip and in Info).
        // texthas / textlacks <words>: some text drawn on screen now holds (doesn't hold) these words
        "texthas" | "textlacks" => {
            let want = rest.join(" ");
            let _ = c.ui.lint();
            let has = c.ui.lint_words.iter().any(|w| w.contains(&want));
            log(&format!("expect {} : {cmd} {want} (texts: {})", if has == (cmd == "texthas") { "ok" } else { "FAILED" }, c.ui.lint_words.join(" \u{A6} ")));
        }
        // winmax: expect the window no bigger than its screen's work area; focusname <shown name>: the keyboard focus
        "winmax" => {
            use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST};
            let h = windows::Win32::Foundation::HWND(v.t_hwnd() as _);
            let mut r = windows::Win32::Foundation::RECT::default();
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(h, &mut r);
                let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi);
            }
            let (w, hh, aw, ah) = (r.right - r.left, r.bottom - r.top, mi.rcWork.right - mi.rcWork.left, mi.rcWork.bottom - mi.rcWork.top);
            log(&format!("expect {} : winmax (window {w}x{hh}, work area {aw}x{ah})", if w <= aw + 16 && hh <= ah + 16 && w > 0 { "ok" } else { "FAILED" }));
        }
        // namehas / namelacks <name>: a shown control has (no shown control has) exactly this name
        "namehas" | "namelacks" => {
            let name = rest.join(" ");
            let has = (0..c.ui.nodes_len()).any(|i| c.ui.alive(i) && c.ui.n(i).name == name);
            log(&format!("expect {} : {cmd} {name}", if has == (cmd == "namehas") { "ok" } else { "FAILED" }));
        }
        "focusname" => {
            let name = rest.join(" ");
            match (0..c.ui.nodes_len()).find(|&i| c.ui.alive(i) && c.ui.n(i).name == name && c.ui.shown_all(i)) {
                Some(id) => c.ui.set_focus(Some(id)),
                None => note = format!("NOT SHOWN {name}"),
            }
        }
        // barmid <tag>: how far Halo's Play button is from the middle of its bar
        "barmid" => note = format!("{} midplay={:.1}", rest.first().copied().unwrap_or("-"), v.t_bar_mid(c.ui)),
        "setbox" => note = format!("setbox={}", v.t_settings_box(c.ui)),
        "nolint" => {
            let kinds = rest.first().copied().unwrap_or("ANY").to_uppercase();
            let words = rest[1.min(rest.len())..].join(" ").replace('_', " ");
            let namey = |l: &str| [".jpg", ".png", ".mp4", ".mp3", ".srt", ":\\", "\u{2026}\\"].iter().any(|x| l.to_lowercase().contains(x));
            let f: Vec<String> = c.ui.lint().into_iter().filter(|l| (kinds == "ANY" || kinds.split(',').any(|k| l.starts_with(k))) && (words.is_empty() || l.contains(&words)) && !((l.starts_with("CUT") || l.starts_with("OFF")) && namey(l))).collect();
            for l in &f {
                log(&format!("LINT nolint | {l}"));
            }
            log(&format!("expect {} : nolint {kinds} {words} ({} found, {} texts, {} controls; window {:.0}x{:.0})", if f.is_empty() { "ok" } else { "FAILED" }, f.len(), c.ui.lint_seen.0, c.ui.lint_seen.1, c.ui.w, c.ui.h));
        }
        // lint <tag>: the boundary sweep's checker over what is on screen now; one "LINT <tag> | ..." line per finding
        "lint" => {
            let tag = rest.first().copied().unwrap_or("-");
            let f = c.ui.lint();
            for l in &f {
                log(&format!("LINT {tag} | {l}"));
            }
            log(&format!("TEXTS {tag} | {}", c.ui.lint_words.join(" \u{A6} ")));
            note = format!("lint {tag} findings={} texts={} controls={}", f.len(), c.ui.lint_seen.0, c.ui.lint_seen.1);
            // a picture of every screen with a finding (and of every screen with `--lint-shots`)
            if !f.is_empty() || util::flag("--lint-shots") {
                let out = util::arg("--out").unwrap_or_else(|| ".".into());
                let _ = util::grab_window(windows::Win32::Foundation::HWND(v.t_hwnd() as _), &format!("{out}\\lint-{tag}.png"));
            }
        }
        "grab" => {
            let out = util::arg("--out").unwrap_or_else(|| ".".into());
            let p = format!("{out}\\{}.png", rest.first().copied().unwrap_or("grab"));
            // (`--lint`: checked like every test picture; `--lint-only`: the picture only when something was found)
            note = if crate::vtest::lint_here(c, rest.first().copied().unwrap_or("grab")) { format!("grab={}", util::grab_window(windows::Win32::Foundation::HWND(v.t_hwnd() as _), &p)) } else { "grab left out (lint-only, nothing found)".into() };
        }
        // the editor / Settings test steps of vtest (`ed page 1`, `ed swatch0`, `ed close`, `ed search x`...)
        "ed" => note = format!("ed -> {}", v.t_ed(c, &rest.join(" "))),
        // latin: every text now in the window without one Cyrillic letter (for a run in Russian: what was left in English)
        "latin" => {
            let ui = &*c.ui;
            let mut out: Vec<&str> = Vec::new();
            for (k, n) in ui.nodes.iter().enumerate() {
                if !ui.alive(k as crate::ui::Id) {
                    continue;
                }
                let t = match &n.kind {
                    crate::ui::Kind::Label { text, .. } | crate::ui::Kind::Toast { text, .. } | crate::ui::Kind::Tooltip { text } => text.as_str(),
                    crate::ui::Kind::Button { label, .. } | crate::ui::Kind::Switch { label, .. } => label.as_str(),
                    _ => continue,
                };
                let word = t.split(|c: char| !c.is_ascii_alphabetic()).any(|w| w.len() > 2);
                if word && !t.chars().any(|c| ('\u{400}'..='\u{4FF}').contains(&c)) && !out.contains(&t) {
                    out.push(t);
                }
            }
            note = format!("latin {out:?}");
        }
        "setscroll" => v.t_settings_scroll(c, num(0, 0.0) as f32),
        "monkey" => {
            *MONKEY.lock().unwrap() = (num(0, 1.0) as u64 | 1, num(1, 100.0) as u32, num(2, 50.0) as u32);
            log(&format!("#{i} {op} => start {}", state(v, c)));
            return Some(0.05);
        }
        // allbuttons <label>: every control button the pointer can reach now, clicked one by one (posted, or the
        // real mouse on visible runs); each must ask for its own action and nothing else (actions are only noted)
        // swclick <words>: the open Settings page's switch whose name has these words (`_` = space), clicked like a mouse
        "swclick" => {
            let want = rest.join(" ").replace('_', " ").to_lowercase();
            let hit = named_switches(v, c).into_iter().map(|x| x.0).find(|n| n.to_lowercase().contains(&want));
            note = match hit.as_ref().and_then(|n| switch_in_view(v, c, n).map(|x| (n.clone(), x))) {
                Some((n, (on, _, x, y))) => format!("swclick \"{n}\" (was {on}) {}", press_at(c, x, y)),
                None => {
                    log(&format!("expect FAILED : swclick {want} : no such switch"));
                    "no such switch".into()
                }
            };
        }
        // buttons: what the pointer can reach on the window now (bars shown): "name (action)"
        "buttons" => {
            v.t_bars(c.ui, true);
            if c.ui.layout_dirty {
                c.ui.layout();
            }
            note = format!("buttons={}", v.t_act_buttons(c.ui).iter().map(|b| format!("{} ({})", b.1, b.2)).collect::<Vec<_>>().join(", "));
        }
        "allswitches" => {
            *SWEEP.lock().unwrap() = Some(Sweep { page: 0, k: 0, phase: 0, name: String::new(), was_on: false, texts: Default::default(), after: Default::default(), ok: 0, bad: 0, skip: rest.iter().map(|w| w.replace('_', " ")).collect(), skipped: Vec::new(), done: Vec::new(), sname: String::new() });
            note = "allswitches: start".into();
        }
        "allbuttons" => {
            v.t_bars(c.ui, true);
            if c.ui.layout_dirty {
                c.ui.layout();
            }
            let list = v.t_act_buttons(c.ui);
            let names: Vec<String> = list.iter().map(|b| format!("{} ({})", b.1, b.2)).collect();
            log(&format!("#{i} {op} => {} buttons at {:.0}x{:.0}: {}", list.len(), c.ui.w, c.ui.h, names.join(", ")));
            if list.is_empty() {
                log(&format!("expect FAILED : allbuttons {} : no buttons", rest.join(" ")));
            }
            EACH_ON.store(true, std::sync::atomic::Ordering::Relaxed);
            *EACH.lock().unwrap() = Some(Each { list, i: 0, bad: 0, label: rest.join(" ") });
            return Some(0.3);
        }
        // size <w> <h>: the window's client area made that big (logical units)
        "size" => {
            let (w, h) = (num(0, 800.0), num(1, 600.0));
            let mut rc = windows::Win32::Foundation::RECT::default();
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(c.hwnd, &mut rc);
            }
            let s = if c.ui.w > 0.0 { rc.right as f64 / c.ui.w as f64 } else { 1.0 };
            let (pw, ph) = ((w * s).round() as i32, (h * s).round() as i32);
            c.acts.push(Act::Call(Box::new(move |hw| unsafe {
                use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER};
                let _ = SetWindowPos(hw, None, 0, 0, pw, ph, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
            })));
            note = format!("size {pw}x{ph} px");
        }
        "mark" => {
            let st = state(v, c);
            let k = rest.first().copied().unwrap_or("pos");
            let val = field(&st, k).and_then(|t| t.parse::<f64>().ok()).unwrap_or(f64::NAN);
            *MARK.lock().unwrap() = val;
            note = format!("mark {k}={val}");
        }
        "expect" => {
            v.t_events(c);
            let st = state(v, c);
            let (k, o, want) = (rest.first().copied().unwrap_or(""), rest.get(1).copied().unwrap_or("=="), rest[2.min(rest.len())..].join(" "));
            let got = field(&st, k);
            let ok = match (got, o) {
                (None, _) => false,
                (Some(g), "~") => g.contains(want.as_str()),
                (Some(g), "!~") => !g.contains(want.as_str()),
                (Some(g), _) => {
                    // "mark", or "mark-0.05" / "mark+1": the saved value with a margin
                    let w = match want.strip_prefix("mark") {
                        Some("") => Some(*MARK.lock().unwrap()),
                        Some(d) => d.replace('+', "").parse::<f64>().ok().map(|d| *MARK.lock().unwrap() + d),
                        None => want.parse::<f64>().ok(),
                    };
                    match (g.parse::<f64>().ok(), w) {
                        (Some(a), Some(b)) => match o {
                            "==" => (a - b).abs() < 1e-6,
                            "!=" => (a - b).abs() >= 1e-6,
                            "<" => a < b,
                            "<=" => a <= b + 1e-9,
                            ">" => a > b,
                            ">=" => a >= b - 1e-9,
                            _ => false,
                        },
                        _ => match o {
                            "==" => g == want,
                            "!=" => g != want,
                            _ => false,
                        },
                    }
                }
            };
            log(&format!("#{i} expect {} : {k} {o} {want} (got {:?}) {}", if ok { "ok" } else { "FAILED" }, got, st));
            *NEXT_AT.lock().unwrap() = Some(std::time::Instant::now() + std::time::Duration::from_secs_f64(0.05));
            return Some(0.05);
        }
        "tap" | "dbl" | "rtap" | "pdown" | "pmove" | "pup" | "point" | "drag" | "scroll" | "leave" | "press" | "boxkey" | "type" | "whatsat" | "pick" => note = person(v, c, cmd, &rest),
        _ => note = crate::vtest_two::op(v, c, cmd, &rest).unwrap_or_else(|| "UNKNOWN OP".into()),
    }
    v.t_events(c);
    log(&format!("#{i} {op} => {note} {}", state(v, c)));
    *NEXT_AT.lock().unwrap() = Some(std::time::Instant::now() + std::time::Duration::from_secs_f64(wait));
    Some(wait)
}

/// `--real-pointer` on a visible run (`--show`): `click` / `realkey` use the real mouse and keyboard.
fn real_pointer() -> bool {
    util::flag("--real-pointer") && util::flag("--show")
}

/// A point inside the window (pixels) on the screen.
fn screen_pt(c: &Ctx, x: f32, y: f32) -> (i32, i32) {
    // (the UI's place in the window: the mini player's picture in its square window)
    let mut p = windows::Win32::Foundation::POINT { x: x as i32 + c.ui.origin_px.0, y: y as i32 + c.ui.origin_px.1 };
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::ClientToScreen(c.hwnd, &mut p);
    }
    (p.x, p.y)
}

/// Which window is on top at a screen point: "ours", or the other window's class.
fn window_at(c: &Ctx, x: i32, y: i32) -> String {
    use windows::Win32::UI::WindowsAndMessaging::{GetAncestor, GetClassNameW, WindowFromPoint, GA_ROOT};
    unsafe {
        let w = WindowFromPoint(windows::Win32::Foundation::POINT { x, y });
        if GetAncestor(w, GA_ROOT) == c.hwnd {
            return "ours".into();
        }
        let mut b = [0u16; 128];
        let n = GetClassNameW(w, &mut b);
        format!("another window ({})", String::from_utf16_lossy(&b[..n.max(0) as usize]))
    }
}

/// The person ops (see the top): posted to the window like the real mouse / keyboard.
fn person(v: &mut Viewer, c: &mut Ctx, cmd: &str, rest: &[&str]) -> String {
    use windows::Win32::Foundation::{LPARAM, POINT, WPARAM};
    use windows::Win32::UI::WindowsAndMessaging::*;
    // `tap @<shown name>` (tests): the point found by its name, in the grab's pixels
    let named: Option<Vec<String>> = if rest.first().map(|r| r.starts_with('@')).unwrap_or(false) && matches!(cmd, "tap" | "dbl" | "rtap" | "whatsat" | "pdown" | "pmove" | "pup" | "point") {
        if c.ui.layout_dirty {
            c.ui.layout();
        }
        let name = rest.join(" ")[1..].to_string();
        // (a row of the open menu / side menu by its label first)
        let row = c.ui.t_sub_row(&name).or_else(|| c.ui.t_menu_row(&name));
        match row.or_else(|| c.ui.find_shown(&name, 0.5)) {
            Some((x, y)) => Some(vec![format!("{}", (x * c.ui.scale) as i32), format!("{}", (y * c.ui.scale) as i32)]),
            None => return format!("NO SPOT for {name}"),
        }
    } else {
        None
    };
    let rest: Vec<&str> = match &named {
        Some(v) => v.iter().map(|s| s.as_str()).collect(),
        None => rest.to_vec(),
    };
    // `bar:<0..1>` = a point on the time bar, `info:<fx>:<fy>` = in the Info pane, `val:<name>` = a value of it
    let spots: Vec<String> = rest
        .iter()
        .flat_map(|r| {
            let p = match r.split_once(':') {
                Some(("bar", f)) => v.t_bar_point(c.ui, f.parse().unwrap_or(0.5)),
                Some(("info", f)) => {
                    let mut it = f.split(':').filter_map(|x| x.parse::<f32>().ok());
                    v.t_info_point(c.ui, it.next().unwrap_or(0.5), it.next().unwrap_or(0.5))
                }
                Some(("val", name)) => v.t_info_value(c.ui, name),
                // (a word of the subtitles)
                // (`word:quiet:0:-9` = that far beside it)
                Some(("word", w)) => {
                    let mut it = w.split(':');
                    let name = it.next().unwrap_or("");
                    let mut by = || it.next().and_then(|x| x.parse::<f32>().ok()).unwrap_or(0.0);
                    let (dx, dy) = (by(), by());
                    v.t_words_places(c.ui).iter().find(|p| p.1 == name).map(|p| (p.2 + dx, p.3 + dy))
                }
                _ => return vec![r.to_string()],
            };
            match p {
                Some((x, y)) => vec![format!("{}", (x * c.ui.scale) as i32), format!("{}", (y * c.ui.scale) as i32)],
                None => vec!["NOTHERE".into()],
            }
        })
        .collect();
    let rest: Vec<&str> = spots.iter().map(|s| s.as_str()).collect();
    let rest = &rest[..];
    let n = |k: usize| rest.get(k).and_then(|s| s.parse::<f64>().ok());
    // a point of the grab (pixels) in the window (client pixels; the mini player's picture box is offset)
    let (hwnd, origin) = (c.hwnd, c.ui.origin_px);
    let at = |k: usize| -> Option<(i32, i32)> { Some((n(k)? as i32 + origin.0, n(k + 1)? as i32 + origin.1)) };
    let lp = |p: (i32, i32)| LPARAM(((p.1 as u32 & 0xffff) << 16 | (p.0 as u32 & 0xffff)) as isize);
    let post = |m: u32, w: usize, l: LPARAM| unsafe {
        let _ = PostMessageW(Some(hwnd), m, WPARAM(w), l);
    };
    let held = || if HELD.load(std::sync::atomic::Ordering::Relaxed) { 1usize } else { 0 };
    let what_at = |c: &mut Ctx, p: (i32, i32)| -> String {
        if c.ui.layout_dirty {
            c.ui.layout();
        }
        let (x, y) = (p.0 as f32 / c.ui.scale, p.1 as f32 / c.ui.scale);
        let h = c.ui.hit(x, y).map(|h| format!("\"{}\"", c.ui.n(h).name)).unwrap_or_else(|| "nothing".into());
        format!("at {:.0},{:.0} DIPs: {h} ({:?})", x, y, c.ui.hit_kind(x, y))
    };
    match cmd {
        "tap" | "dbl" | "rtap" | "pdown" | "pmove" | "pup" => {
            let Some(p) = at(0) else { return "NO POINT (x y in the grab's pixels)".into() };
            let here = what_at(c, p);
            // a visible run with `--real-pointer`: the real mouse (Windows makes the double-click), only on our window
            if real_pointer() {
                use windows::Win32::UI::Input::KeyboardAndMouse::*;
                let mut q = POINT { x: p.0, y: p.1 };
                unsafe {
                    let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut q);
                }
                let mine = window_at(c, q.x, q.y);
                if mine != "ours" {
                    return format!("{cmd} NOT DONE: {mine} is there");
                }
                let m = |f: MOUSE_EVENT_FLAGS| crate::vtest_behind::mouse(q.x, q.y, f);
                match cmd {
                    "tap" => {
                        m(MOUSE_EVENT_FLAGS(0));
                        m(MOUSEEVENTF_LEFTDOWN);
                        m(MOUSEEVENTF_LEFTUP);
                    }
                    "dbl" => {
                        m(MOUSE_EVENT_FLAGS(0));
                        for _ in 0..2 {
                            m(MOUSEEVENTF_LEFTDOWN);
                            m(MOUSEEVENTF_LEFTUP);
                        }
                    }
                    "rtap" => {
                        m(MOUSE_EVENT_FLAGS(0));
                        m(MOUSEEVENTF_RIGHTDOWN);
                        m(MOUSEEVENTF_RIGHTUP);
                    }
                    "pdown" => {
                        m(MOUSE_EVENT_FLAGS(0));
                        m(MOUSEEVENTF_LEFTDOWN);
                        HELD.store(true, std::sync::atomic::Ordering::Relaxed);
                    }
                    "pmove" => m(MOUSE_EVENT_FLAGS(0)),
                    _ => {
                        m(MOUSEEVENTF_LEFTUP);
                        HELD.store(false, std::sync::atomic::Ordering::Relaxed);
                    }
                }
                return format!("{cmd} (real mouse) {here}");
            }
            match cmd {
                "tap" => {
                    post(WM_MOUSEMOVE, 0, lp(p));
                    post(WM_LBUTTONDOWN, 1, lp(p));
                    post(WM_LBUTTONUP, 0, lp(p));
                }
                "dbl" => {
                    post(WM_MOUSEMOVE, 0, lp(p));
                    post(WM_LBUTTONDOWN, 1, lp(p));
                    post(WM_LBUTTONUP, 0, lp(p));
                    post(WM_LBUTTONDBLCLK, 1, lp(p));
                    post(WM_LBUTTONUP, 0, lp(p));
                }
                "rtap" => {
                    post(WM_MOUSEMOVE, 0, lp(p));
                    post(WM_RBUTTONDOWN, 2, lp(p));
                    post(WM_RBUTTONUP, 0, lp(p));
                }
                "pdown" => {
                    post(WM_MOUSEMOVE, 0, lp(p));
                    post(WM_LBUTTONDOWN, 1, lp(p));
                    HELD.store(true, std::sync::atomic::Ordering::Relaxed);
                }
                "pmove" => post(WM_MOUSEMOVE, held(), lp(p)),
                _ => {
                    post(WM_LBUTTONUP, 0, lp(p));
                    HELD.store(false, std::sync::atomic::Ordering::Relaxed);
                }
            }
            format!("{cmd} {here}")
        }
        // the pointer rests there (a posted move is followed by Windows' own "it left": the real mouse is elsewhere)
        "point" | "pointq" => {
            let Some(p) = at(0) else { return "NO POINT".into() };
            let (x, y) = ((p.0 - origin.0) as f32 / c.ui.scale, (p.1 - origin.1) as f32 / c.ui.scale);
            c.ui.mouse_move(x, y);
            format!("point at {x:.0},{y:.0}")
        }
        "drag" => {
            let (Some(a), Some(b)) = (at(0), at(2)) else { return "NO POINTS (x1 y1 x2 y2)".into() };
            let steps = n(4).unwrap_or(8.0).max(1.0) as i32;
            let here = what_at(c, a);
            post(WM_MOUSEMOVE, 0, lp(a));
            post(WM_LBUTTONDOWN, 1, lp(a));
            for k in 1..=steps {
                let q = (a.0 + (b.0 - a.0) * k / steps, a.1 + (b.1 - a.1) * k / steps);
                post(WM_MOUSEMOVE, 1, lp(q));
            }
            post(WM_LBUTTONUP, 0, lp(b));
            format!("drag from {here}")
        }
        "scroll" => {
            let Some(p) = at(0) else { return "NO POINT".into() };
            let notches = n(2).unwrap_or(-1.0);
            let here = what_at(c, p);
            let mut sp = POINT { x: p.0, y: p.1 };
            unsafe {
                let _ = windows::Win32::Graphics::Gdi::ClientToScreen(hwnd, &mut sp);
            }
            post(WM_MOUSEMOVE, 0, lp(p));
            let d = (notches * 120.0) as i16 as u16 as usize;
            post(WM_MOUSEWHEEL, d << 16, lp((sp.x, sp.y)));
            format!("scroll {notches} {here}")
        }
        "leave" => {
            post(0x02A3 /* WM_MOUSELEAVE */, 0, LPARAM(0));
            "the pointer left the window".into()
        }
        "press" => {
            // (`press del held`: the key is still held down, Windows repeats it once)
            let held = rest.len() > 1 && rest.last() == Some(&"held");
            let name = rest[..rest.len() - held as usize].join(" ").to_lowercase();
            let mut parts: Vec<&str> = name.split('+').collect();
            let key = parts.pop().unwrap_or("");
            let (ctrl, shift) = (parts.contains(&"ctrl"), parts.contains(&"shift"));
            let Some(vk) = key_code(key) else { return format!("UNKNOWN KEY {key}") };
            if ctrl || shift {
                return format!("{name}: the key handler took it {}", v.t_key(c, vk, shift, ctrl));
            }
            let scan = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::MapVirtualKeyW(vk as u32, windows::Win32::UI::Input::KeyboardAndMouse::MAPVK_VK_TO_VSC) } as isize;
            let mark = (crate::window::TEST_KEY as isize) << 25;
            post(WM_KEYDOWN, vk as usize, LPARAM(1 | scan << 16 | mark | if held { 0x4000_0000 } else { 0 }));
            post(WM_KEYUP, vk as usize, LPARAM(1 | scan << 16 | mark | 0xC000_0000u32 as isize));
            format!("pressed {name}")
        }
        // Ctrl+<letter> to the text box in use (`press` gives those to the viewer)
        "boxkey" => {
            let Some(vk) = rest.first().and_then(|k| key_code(&k.to_lowercase())) else { return "UNKNOWN KEY".into() };
            format!("the box took it: {}", c.ui.key_down(vk, false, true))
        }
        "type" => {
            let text = rest.join(" ");
            let mark = (crate::window::TEST_KEY as isize) << 25;
            for u in text.encode_utf16() {
                post(WM_CHAR, u as usize, LPARAM(1 | mark));
            }
            format!("typed {text:?}")
        }
        "whatsat" => match at(0) {
            Some(p) => format!("{} | tip {:?}", what_at(c, p), c.ui.t_tip_text()),
            None => "NO POINT".into(),
        },
        "pick" => {
            let f = rest.join(" ");
            *crate::shell::PICK.lock().unwrap() = if f.is_empty() { None } else { Some(std::path::PathBuf::from(&f)) };
            format!("the next Open window chooses {f:?}")
        }
        _ => String::new(),
    }
}

fn key_code(k: &str) -> Option<u16> {
    Some(match k {
        "esc" | "escape" => 0x1B,
        "enter" | "return" => 0x0D,
        "space" => 0x20,
        "tab" => 0x09,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "home" => 0x24,
        "end" => 0x23,
        "pgup" | "pageup" => 0x21,
        "pgdn" | "pagedown" => 0x22,
        "del" | "delete" => 0x2E,
        "back" | "backspace" => 0x08,
        "plus" => 0xBB,
        "minus" => 0xBD,
        "comma" => 0xBC,
        "period" => 0xBE,
        "lbracket" => 0xDB,
        "rbracket" => 0xDD,
        "backslash" => 0xDC,
        _ if k.len() > 1 && k.starts_with('f') && k[1..].parse::<u16>().map(|n| (1..=12).contains(&n)).unwrap_or(false) => 0x6F + k[1..].parse::<u16>().ok()?,
        _ if k.len() == 1 && k.as_bytes()[0].is_ascii_alphanumeric() => k.to_ascii_uppercase().as_bytes()[0] as u16,
        _ => return None,
    })
}
