// Hidden tests of the viewer (`--test <name>`, cloaked windows, scratch settings). Each logs its numbers and closes.
//   switch   : 40 slow switches (4/s) then 60 fast ones (60/s): time from asking to the picture being drawn
//   shots    : PNGs of every look (rest, info, menus, dialog, Settings, counter sizes, glow strengths, video layout)
//   zoom     : zoom in past the screen-size picture (full decode), pan, turn, fit
//   sleep    : let go of the pictures (as when minimized), then wake: time until the picture is back
//   mem      : stays open 8 s (memory is read from outside, tests\run1b.ps1)
//   settings : settings.ini round trips (1.x lines kept, ranges, preload off)
use crate::anim;
use crate::images;
use crate::ui::Kind;
use crate::util::{self, Rect};
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};

thread_local! { static MINI_SIZES: std::cell::RefCell<Vec<(i32, i32)>> = const { std::cell::RefCell::new(Vec::new()) }; }
thread_local! { static MINI_WINS: std::cell::RefCell<Vec<(i32, i32)>> = const { std::cell::RefCell::new(Vec::new()) }; }

/// The window's own inside (pixels), the square window's whole square.
fn window_size(v: &Viewer) -> (i32, i32) {
    let mut r = windows::Win32::Foundation::RECT::default();
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(windows::Win32::Foundation::HWND(v.t_hwnd() as _), &mut r);
    }
    (r.right - r.left, r.bottom - r.top)
}

/// The window's inside (pixels).
fn client_size(v: &Viewer) -> (i32, i32) {
    let mut r = windows::Win32::Foundation::RECT::default();
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::GetClientRect(windows::Win32::Foundation::HWND(v.t_hwnd() as _), &mut r);
    }
    // the mini player's square window: its picture's box
    if let Some(b) = crate::window::mini_box_of(windows::Win32::Foundation::HWND(v.t_hwnd() as _)) {
        return (b.right - b.left, b.bottom - b.top);
    }
    (r.right - r.left, r.bottom - r.top)
}

pub struct VTest {
    pub name: String,
    pub next: f64,
    step: u32,
    t0: f64,
    /// When the step now waiting began (each step may wait 60 s; the audit runs for minutes).
    wait_from: f64,
    mark: usize,
    pub looks: Vec<&'static str>,
    c0: u64,
    p0: u64,
    t1: f64,
    threads: Vec<(u32, String, u64)>,
    /// stillness test: (look, control, phase), resting pixels, the label changes measured, the worst one
    still: (usize, usize, u32),
    still_rest: (Vec<u8>, i32),
    still_d: Vec<u8>,
    still_worst: u8,
    still_sel: usize,
}

impl VTest {
    pub fn new(name: &str) -> VTest {
        VTest { name: name.into(), next: anim::clock() + 0.2, step: 0, t0: anim::clock(), wait_from: anim::clock(), mark: 0, looks: crate::util::arg("--looks").map(|s| s.split(',').map(|x| &*Box::leak(x.to_string().into_boxed_str())).collect()).unwrap_or_else(|| vec!["Halo", "Ink", "Glass", "Photos", "Clean", "Midnight", "Neutral", "Custom"]), c0: 0, p0: 0, t1: 0.0, threads: Vec::new(), still: (0, 0, 0), still_rest: (Vec::new(), 0), still_d: Vec::new(), still_worst: 0, still_sel: 0 }
    }
    pub fn first_look(&self) -> Option<&'static str> {
        self.looks.first().copied()
    }
    /// Tests never let the window go to sleep, except the ones about just that. (This is why no test saw that a
    /// paused video lost its player for good when the window was minimized: 30 Nov 2026.)
    pub fn keep_awake(&self) -> bool {
        !matches!(self.name.as_str(), "sleep" | "clickback") && !util::flag("--really-sleeps")
    }
}

fn stats(v: &[f64]) -> String {
    if v.is_empty() {
        return "none".into();
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let q = |p: f64| s[((s.len() - 1) as f64 * p).round() as usize];
    format!("n={} median={:.2} ms p90={:.2} ms max={:.2} ms", s.len(), q(0.5), q(0.9), s[s.len() - 1])
}

fn ready(v: &Viewer) -> bool {
    v.t_shown_is_cur() && !v.t_listing() && images::pending() == 0
}

pub fn tick(v: &mut Viewer, c: &mut Ctx) -> bool {
    if v.test.as_ref().map(|t| t.name == "grid").unwrap_or(false) {
        crate::vtest_grid::tick(c);
    }
    false
}

pub fn timer(v: &mut Viewer, c: &mut Ctx) {
    let Some(t) = v.test.as_ref() else { return };
    let now = anim::clock();
    if now < t.next - 0.002 {
        return;
    }
    let (name, step) = (t.name.clone(), t.step);
    let r = script(v, c, &name, step);
    let Some(t) = v.test.as_mut() else { return };
    match r {
        Some(w) => {
            t.step += 1;
            t.next = anim::clock() + w;
            t.wait_from = t.next;
        }
        None => {
            if anim::clock() - t.wait_from > 60.0 {
                util::log(&format!("test {name}: gave up at step {step} (60 s)"));
                c.acts.push(Act::Close);
                v.test = None;
                return;
            }
            t.next = anim::clock() + 0.03;
        }
    }
}

/// `--lint` (the final release check's boundary sweep): every picture a test takes is also checked by `Ui::lint`,
/// one "LINT <picture> | ..." line per finding and a count line either way.
/// false = `--lint-only` and nothing found: the picture itself can be left out (the big sweep keeps only pictures
/// of findings).
pub(crate) fn lint_here(c: &mut Ctx, tag: &str) -> bool {
    if !util::flag("--lint") {
        return true;
    }
    let f = c.ui.lint();
    for l in &f {
        util::log(&format!("LINT {tag} | {l}"));
    }
    util::log(&format!("TEXTS {tag} | {}", c.ui.lint_words.join(" \u{A6} ")));
    util::log(&format!("LINTED {tag} findings={} texts={} controls={} window={:.0}x{:.0}", f.len(), c.ui.lint_seen.0, c.ui.lint_seen.1, c.ui.w, c.ui.h));
    !f.is_empty() || !util::flag("--lint-only")
}

pub(crate) fn shot(c: &mut Ctx, n: &str) {
    if !lint_here(c, n) {
        return;
    }
    let out = util::arg("--out").unwrap_or_else(|| ".".into());
    c.ui.shot = Some(format!("{out}\\{n}.png"));
    c.ui.base_dirty = true;
    // `--screen-shots` (visible runs): also what the SCREEN shows there 0.5 s later (DirectComposition layers, the
    // video, glass: the in-app shot is the window's own drawing only)
    if util::flag("--screen-shots") && util::flag("--show") {
        let (h, p) = (c.hwnd.0 as isize, format!("{out}\\{n}.screen.png"));
        let _ = std::thread::Builder::new().name("screenshot".into()).spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(500));
            let ok = util::grab_window(windows::Win32::Foundation::HWND(h as _), &p);
            util::log(&format!("screen grab {p}: {ok}"));
        });
    }
}

fn close(v: &mut Viewer, c: &mut Ctx) -> Option<f64> {
    util::log(&format!("test {} end", v.test.as_ref().map(|t| t.name.clone()).unwrap_or_default()));
    c.acts.push(Act::Close);
    Some(10.0)
}

/// One step; Some(wait) = go on after `wait` s, None = try this step again soon (waiting for something).
fn script(v: &mut Viewer, c: &mut Ctx, name: &str, step: u32) -> Option<f64> {
    if step == 0 && name == "bad" {
        return if v.t_listing() || images::pending() > 0 { None } else { Some(0.5) };
    }
    if name == "welcome2" {
        return crate::vtest_seek::welcome2(v, c, step);
    }
    if name == "folderwatch" {
        return crate::vtest_seek::folderwatch(v, c, step);
    }
    if name == "turnjpeg" {
        return crate::vtest_seek::turnjpeg(v, c, step);
    }
    if name == "tray" {
        return crate::vtest_seek::tray(v, c, step);
    }
    if name == "gridshuffle" {
        return crate::vtest_seek::gridshuffle(v, c, step);
    }
    if step == 0 && name == "welcome" {
        return Some(0.8);
    }
    if step == 1 && name == "welcome" {
        shot(c, "w1_welcome");
        return Some(0.4);
    }
    if step >= 2 && name == "welcome" {
        return close(v, c);
    }
    // `--test opsnow`: the op script without waiting for "everything loaded" (files that never get ready)
    if name == "opsnow" {
        return crate::vtest_ops::script(v, c, step + 1);
    }
    if step == 0 {
        if !ready(v) {
            return None;
        }
        let (n, r) = v.t_slots();
        util::log(&format!("test {name}: ready, {} files, {n} slots ({r} ready), startup marks: {}", v.t_files(), util::marks()));
        if let Some(p) = util::arg("--preload").and_then(|s| s.parse::<u32>().ok()) {
            v.t_set_preload(c, p);
            return Some(0.3);
        }
        return Some(0.2);
    }
    match name {
        "play" => return play_script(v, c, step),
        "loop" => return loop_script(v, c, step),
        "formats" => return formats_script(v, c, step),
        "vswitch" => return vswitch_script(v, c, step),
        "stay" => return stay_script(v, c, step),
        "hold" => return hold_script(v, c, step),
        "vshots" => return vshots_script(v, c, step),
        "spam" => return spam_script(v, c, step),
        "tracks" => return tracks_script(v, c, step),
        "keys2" => return keys2_script(v, c, step),
        "stats" => return stats_script(v, c, step),
        "glass" => return glass_script(v, c, step),
        "setveil" => return setveil_script(v, c, step),
        "menus" => return menus_script(v, c, step),
        "speedfit" => return speedfit_script(v, c, step),
        "tbar" => return tbar_script(v, c, step),
        "abband" => return abband_script(v, c, step),
        "minivol" => return minivol_script(v, c, step),
        "menuover" => return menuover_script(v, c, step),
        "watch" => return watch_script(v, c, step),
        "holdlost" => return holdlost_script(v, c, step),
        "round2" => return round2_script(v, c, step),
        "skipshot" => return skipshot_script(v, c, step),
        "memtour" => return memtour_script(v, c, step),
        "memsettle" => return memsettle_script(v, c, step),
        "round3" => return round3_script(v, c, step),
        "preloadbench" => return preloadbench_script(v, c, step),
        "menusizes" => return menusizes_script(v, c, step),
        "framemap" => return crate::vtest_framemap::script(v, c, step),
        "grid" => return crate::vtest_grid::script(v, c, step),
        "keys4a" => return crate::vtest_keys::script(v, c, step),
        "baredit" => return crate::vtest_bars::script(v, c, step),
        "editmode" => return crate::vtest_edit::script(v, c, step),
        "editstress" => return crate::vtest_edit::stress(v, c, step),
        "pace" => return crate::vtest_pace::script(v, c, step),
        "fullflash" => return crate::vtest_two::script(v, c, step),
        "switchflash" => return crate::vtest_flash::script(v, c, step),
        "mixed" => return crate::vtest_mixed::script(v, c, step),
        "playbox" => return crate::vtest_mixed::playbox(v, c, step),
        "playburst" => return crate::vtest_mixed::playburst(v, c, step),
        "seticons" => return crate::vtest_mixed::seticons(v, c, step),
        "iconpx" => return crate::vtest_mixed::iconpx(v, c, step),
        "miniwheel" => return crate::vtest_mixed::miniwheel(v, c, step),
        "gaps1" => return crate::vtest_mixed::gaps1(v, c, step),
        "deadsound" => return crate::vtest_mixed::deadsound(v, c, step),
        "edgeseek" => return crate::vtest_seek::edgeseek(v, c, step),
        "tinypx" => return crate::vtest_seek::tinypx(v, c, step),
        "sharesync" => return crate::vtest_seek::sharesync(v, c, step),
        "midplay" => return crate::vtest_seek::midplay(v, c, step),
        "tracks2" => return crate::vtest_seek::tracks2(v, c, step),
        "bigscreen" => return crate::vtest_seek::bigscreen(v, c, step),
        "saveas" => return crate::vtest_seek::saveas(v, c, step),
        "copyframe" => return crate::vtest_seek::copyframe(v, c, step),
        "subs" => return crate::vtest_captions::script(v, c, step),
        "words" => return crate::vtest_words::script(v, c, step),
        "wordsline" => return crate::vtest_words::line(v, c, step),
        "wordsgone" => return crate::vtest_words::gone(v, c, step),
        "wordslint" => return crate::vtest_words::lint_all(v, c, step),
        "wordsround" => return crate::vtest_words::round(v, c, step),
        "wordshots" => return crate::vtest_words::shots(v, c, step),
        "subsbench" => return crate::vtest_captions::bench(v, c, step),
        "subedit" => return crate::vtest_subedit::script(v, c, step),
        "subeditvtt" => return crate::vtest_subedit::script_vtt(v, c, step),
        "burn" => return crate::vtest_burn::script(v, c, step),
        "smooth" => return crate::vtest_smooth::script(v, c, step),
        "cover" => return crate::vtest_cover::script(v, c, step),
        "skipwheel" => return crate::vtest_skipwheel::script(v, c, step),
        "ops" => return crate::vtest_ops::script(v, c, step),
        "moretext" => return crate::vtest_4d::moretext(v, c, step),
        "accents" => return crate::vtest_4d::accents(v, c, step),
        "update" => return crate::vtest_4d::update(v, c, step),
        "updated" => return crate::vtest_4d::updated(v, c, step),
        "syspages" => return crate::vtest_4d::syspages(v, c, step),
        "capmeasure" => return crate::vtest_capmeasure::script(v, c, step),
        "capmake" => return crate::vtest_capmake::script(v, c, step),
        "addonget" => return crate::vtest_addons::script(v, c, step, false),
        "addonnet" => return crate::vtest_addons::script(v, c, step, true),
        "ctxkey" => return crate::vtest_seek::ctxkey(v, c, step),
        "hidereset" => return crate::vtest_seek::hidereset(v, c, step),
        "fonts" => return crate::vtest_seek::fonts(v, c, step),
        "notetip" => return crate::vtest_seek::notetip(v, c, step),
        "stopslide" => return crate::vtest_seek::stopslide(v, c, step),
        "glassslider" => return crate::vtest_seek::glass(v, c, step),
        "glasslive" => return crate::vtest_4b::glasslive(v, c, step),
        "glasspreview" => return crate::vtest_4b::glasspreview(v, c, step),
        "gaps2" => return crate::vtest_4b::gaps2(v, c, step),
        "corners" => return crate::vtest_4b::corners(v, c, step),
        "cornersreal" => return crate::vtest_corners::script(v, c, step),
        "behindreal" => return crate::vtest_behind::script(v, c, step),
        "glassreal" => return crate::vtest_behind::glassreal(v, c, step),
        "movesize" => return crate::vtest_behind::movesize(v, c, step),
        "browserreal" => return crate::vtest_behind::browserreal(v, c, step),
        "framecheck" => return crate::vtest_behind::framecheck(v, c, step),
        "volsteps" => return crate::vtest_4b::volsteps(v, c, step),
        "wheelvol" => return crate::vtest_wheelvol::script(v, c, step),
        "wheelmap" => return crate::vtest_wheelmap::script(v, c, step),
        "edshots" => return crate::vtest_edshots::script(v, c, step),
        "cropframe" => return crate::vtest_cropframe::script(v, c, step),
        "cropdrag" => return crate::vtest_cropdrag::script(v, c, step),
        "cropshape" => return crate::vtest_cropshape::script(v, c, step),
        "winedges" => return crate::vtest_winedges::script(v, c, step),
        "ratesaves" => return crate::vtest_ratesaves::script(v, c, step),
        "editor" => return crate::vtest_editor::script(v, c, step),
        "trimplay" => return crate::vtest_trim::script(v, c, step),
        "trimkeys" => return crate::vtest_trimkeys::script(v, c, step),
        "discordfit" => return crate::vtest_discord::script(v, c, step),
        "nosound" => return crate::vtest_nosound::script(v, c, step),
        "trimwidths" => return crate::vtest_trimwidth::script(v, c, step),
        "holdpill" => return crate::vtest_holdpill::script(v, c, step),
        "vplace" => return crate::vtest_seek::vplace(v, c, step),
        "wheelreal" => return crate::vtest_seek::wheelreal(v, c, step),
        "clickback" => return crate::vtest_mixed::clickback(v, c, step),
        "editcheck" => return crate::vtest_edit::check_script(v, c, step),
        "watch4a" => return crate::vtest_watch::script(v, c, step),
        "menus4a" => return crate::vtest_keys::menus_script(v, c, step),
        "strip" => return crate::vtest_grid::strip_script(v, c, step),
        "switch" => {
            let slow = 40;
            let fast = 60;
            match step {
                1 => {
                    if images::pending() > 0 {
                        return None;
                    }
                    // `--mini`: the same in the mini player (with `--mini-settle`: the window reshapes only once
                    // switching stops, as on the screen)
                    if util::flag("--mini") && !v.t_mini() {
                        v.t_act(c, "mini");
                        return None;
                    }
                    v.switch_ms.clear();
                    MINI_SIZES.with(|m| m.borrow_mut().clear());
                    Some(0.05)
                }
                s if s >= 2 && s < 2 + slow => {
                    v.t_step(c, 1);
                    Some(0.25)
                }
                s if s == 2 + slow => {
                    util::log(&format!("test switch: slow (4 per second, preload {}): shown after {}", v.s.preload, stats(&v.switch_ms)));
                    let inst = v.switch_ms.iter().filter(|m| **m < 1.0).count();
                    util::log(&format!("test switch: slow: {inst} of {} switches were instant (picture ready, drawn in the same frame)", v.switch_ms.len()));
                    let (cm, ws) = util::proc_mem();
                    util::log(&format!("test switch: memory while switching: commit {cm:.1} MB, working set {ws:.1} MB (preload {})", v.s.preload));
                    v.switch_ms.clear();
                    Some(0.5)
                }
                s if s > 2 + slow && s <= 2 + slow + fast => {
                    v.t_step(c, 1);
                    if v.t_mini() {
                        let r = client_size(v);
                        MINI_SIZES.with(|m| m.borrow_mut().push(r));
                        let w = window_size(v);
                        MINI_WINS.with(|m| m.borrow_mut().push(w));
                    }
                    Some(1.0 / 60.0)
                }
                s if s == 3 + slow + fast => {
                    if !ready(v) {
                        return None;
                    }
                    util::log(&format!("test switch: fast (60 per second, 60 asked): shown after {}", stats(&v.switch_ms)));
                    let (n, r) = v.t_slots();
                    util::log(&format!("test switch: slots at the end {n} ({r} ready)"));
                    if v.t_mini() {
                        let mut sizes = MINI_SIZES.with(|m| m.borrow().clone());
                        sizes.dedup();
                        let mut wins = MINI_WINS.with(|m| m.borrow().clone());
                        wins.dedup();
                        let square = crate::window::mini_box_of(windows::Win32::Foundation::HWND(v.t_hwnd() as _)).is_some();
                        let settle = util::flag("--mini-settle");
                        if square {
                            // (13 Dec 2026) the square window never changes size while switching (a size change waits
                            // for the screen); the picture's box takes every file's shape in the same frame
                            // (it may grow, once, for a file that needs more room: a panorama's shorter side kept visible)
                            let ok = wins.windows(2).all(|p| p[1].0 >= p[0].0 && p[1].1 >= p[0].1) && wins.len() <= 3;
                            util::log(&format!("test switch: mini player (square window): the window had {} sizes {wins:?} and the picture {} shapes while switching 60 per second: {}", wins.len(), sizes.len(), if ok { "ok" } else { "FAILED (the window changed size while switching)" }));
                        } else {
                            let ok = !settle || sizes.len() <= 2;
                            util::log(&format!("test switch: mini player: {} window shapes while switching 60 per second ({}): {}", sizes.len(), if settle { "it waits until switching stops" } else { "a reshape on every switch" }, if ok { "ok" } else { "FAILED (it reshaped while switching)" }));
                        }
                    }
                    Some(0.5)
                }
                s if s == 4 + slow + fast && v.t_mini() => {
                    // switching stopped: the window has the file's shape now
                    let (cw, ch) = client_size(v);
                    let ok = match v.t_shown_shape(c.ui) {
                        Some(a) => ((cw as f32 / ch.max(1) as f32) / a - 1.0).abs() < 1.6 / cw.min(ch).max(1) as f32 * a.max(1.0 / a) + 0.004,
                        None => true,
                    };
                    util::log(&format!("test switch: mini player after switching stopped: inside {cw}x{ch}, the file's shape {:?}: {}", v.t_shown_shape(c.ui), if ok { "ok" } else { "FAILED" }));
                    Some(0.2)
                }
                _ => close(v, c),
            }
        }
        "shots" => {
            // one action per step; a shot is taken by the frame after its step, so nothing else changes in that step
            let looks = v.test.as_ref().unwrap().looks.clone();
            let per_look: &[&str] = &[
                "look", "wait", "shot v1_rest", "info", "wait", "shot v2_info", "info", "more", "shot v3_more", "closemenu", "context", "shot v4_context", "closemenu",
                "delete", "wait", "shot v5_delete", "closedialog", "settings", "wait", "shot v6_settings", "page1", "wait", "shot v6b_custom", "page0", "closesettings", "counter1", "shot v7_counter_small", "counter0",
                "video", "wait", "shot v8_video", "next", "wait",
            ];
            let tail: &[&str] = &["halo", "glow0", "wait", "shot v9_glow0", "glow1", "shot v9_glow1", "glow2", "shot v9_glow2", "end"];
            let i = (step - 1) as usize;
            let (look, op) = if i < per_look.len() * looks.len() { (looks[i / per_look.len()], per_look[i % per_look.len()]) } else { ("Halo", *tail.get(i - per_look.len() * looks.len()).unwrap_or(&"end")) };
            match op {
                "look" => v.t_set_look(c, look),
                "wait" => {
                    if !ready(v) {
                        return None;
                    }
                }
                "info" => v.t_act(c, "info"),
                "more" => v.t_act(c, "more"),
                "context" => v.t_context(c),
                "closemenu" => c.ui.close_menu(),
                "delete" => v.t_act(c, "delete"),
                "closedialog" => v.t_close_dialog(c),
                "settings" => v.t_act(c, "settings"),
                "closesettings" => v.t_close_settings(c),
                "page1" => v.t_settings_page(c, 1),
                "page0" => v.t_settings_page(c, 0),
                "counter1" if look == "Ink" => v.t_set_counter(c, 1),
                "counter0" if look == "Ink" => v.t_set_counter(c, 0),
                "video" => {
                    for _ in 0..v.t_files() {
                        if v.t_cur_name().ends_with(".mp4") {
                            break;
                        }
                        v.t_step(c, -1);
                    }
                }
                "next" => v.t_step(c, 1),
                "halo" => v.t_set_look(c, "Halo"),
                "glow0" => v.t_set_glow(c, 0),
                "glow1" => v.t_set_glow(c, 1),
                "glow2" => v.t_set_glow(c, 2),
                "end" => return close(v, c),
                s if s.starts_with("shot ") => {
                    let n = &s[5..];
                    if n == "v7_counter_small" && look != "Ink" {
                        return Some(0.0);
                    }
                    shot(c, &format!("{n}_{look}"));
                }
                _ => return Some(0.0),
            }
            Some(0.45)
        }
        "visual" => {
            // run with --show from the Bash tool: the window is on the real screen and grabbed from it (layer order,
            // the dim layer, menu glide frames exactly as the user would see them)
            let looks = v.test.as_ref().unwrap().looks.clone();
            let per_look: &[&str] = &[
                "look", "wait", "grab rest", "delete", "pause", "grab dialog", "closedialog", "more", "pause", "hover1", "pause", "hover8", "grab glide_a", "grab glide_b",
                "pause", "grab glide_end", "closemenu", "settings", "pause", "grab settings", "dropdown", "pause", "grab settings_dropdown", "closemenu", "closesettings",
            ];
            let i = (step - 1) as usize;
            if i >= per_look.len() * looks.len() {
                return close(v, c);
            }
            let (look, op) = (looks[i / per_look.len()], per_look[i % per_look.len()]);
            let out = util::arg("--out").unwrap_or_else(|| ".".into());
            let item_y = |c: &Ctx, idx: usize| -> Option<(f32, f32)> {
                let m = c.ui.open_menu?;
                let r = c.ui.n(m).rect;
                let mut y = r.y + c.ui.theme.menu_pad;
                if let Kind::Menu { items, .. } = &c.ui.n(m).kind {
                    for it in items.iter().take(idx) {
                        y += it.height(c.ui.theme.item_h);
                    }
                    return Some((r.x + r.w / 2.0, y + c.ui.theme.item_h / 2.0));
                }
                None
            };
            match op {
                "look" => v.t_set_look(c, look),
                "wait" => {
                    if !ready(v) {
                        return None;
                    }
                    return Some(0.6);
                }
                "pause" => return Some(0.45),
                "delete" => v.t_act(c, "delete"),
                "closedialog" => v.t_close_dialog(c),
                "more" => v.t_act(c, "more"),
                "hover1" | "hover8" => {
                    if let Some((x, y)) = item_y(c, if op == "hover1" { 1 } else { 8 }) {
                        c.ui.mouse_move(x, y);
                    }
                    return Some(0.035);
                }
                "closemenu" => c.ui.close_menu(),
                "settings" => v.t_act(c, "settings"),
                "dropdown" => {
                    if let Some(d) = v.t_order_dropdown() {
                        c.ui.activate(d);
                    }
                }
                "closesettings" => v.t_close_settings(c),
                s if s.starts_with("grab ") => {
                    let p = format!("{out}\\screen_{}_{look}.png", &s[5..]);
                    let ok = util::grab_window(c.hwnd, &p);
                    util::log(&format!("grab {p}: {ok}"));
                    return Some(0.04);
                }
                _ => {}
            }
            Some(0.3)
        }
        "lookfade" => {
            // with --show: Settings open, the look changed like a click (crossfade), grabbed mid-way and after
            let out = util::arg("--out").unwrap_or_else(|| ".".into());
            let g = |c: &Ctx, n: &str| {
                let p = format!("{out}\\screen_{n}.png");
                util::log(&format!("grab {p}: {}", util::grab_window(c.hwnd, &p)));
            };
            match step {
                1 => {
                    v.t_act(c, "settings");
                    Some(0.6)
                }
                2 => {
                    g(c, "lf0_halo");
                    v.t_change_look(c, 1);
                    Some(0.08)
                }
                3 => {
                    g(c, "lf1_mid");
                    Some(0.5)
                }
                4 => {
                    g(c, "lf2_ink");
                    let r = c.ui.n(c.ui.root).rect;
                    c.ui.wheel(r.cx(), r.cy(), -30.0);
                    Some(0.8)
                }
                5 => {
                    g(c, "lf2b_ink_bottom");
                    v.t_change_look(c, 0);
                    Some(0.6)
                }
                6 => {
                    g(c, "lf3_halo_again");
                    close(v, c)
                }
                _ => close(v, c),
            }
        }
        "edgeline" => {
            // Ink, controls faded: the position line Always / With the controls / Off
            let i = step as usize - 1;
            if i >= 7 {
                return close(v, c);
            }
            match i {
                0 => {
                    v.t_set_look(c, "Ink");
                    Some(0.5)
                }
                k if k % 2 == 1 => {
                    v.t_set_edge(c, (k as u32 - 1) / 2);
                    v.t_bars(c.ui, false);
                    Some(0.8)
                }
                k => {
                    shot(c, &format!("e{}_edgeline", (k - 2) / 2));
                    Some(0.3)
                }
            }
        }
        "settingsgrab" => {
            // with --show (real screen) at a given --w: per look: top bar, "..." menu, Settings top / part-way / bottom
            let looks = ["Halo", "Ink", "Neutral"];
            let ops: &[&str] = &["look", "wait", "grab rest", "more", "grab more", "closemenu", "settings", "grab s1_top", "wheel3", "grab s2_mid", "wheel30", "grab s3_bottom", "closesettings"];
            let i = (step - 1) as usize;
            if i >= ops.len() * looks.len() {
                return close(v, c);
            }
            let (look, op) = (looks[i / ops.len()], ops[i % ops.len()]);
            let out = util::arg("--out").unwrap_or_else(|| ".".into());
            let w = c.ui.w as i32;
            let wheel = |c: &mut Ctx, n: f32| {
                let r = c.ui.n(c.ui.root).rect;
                c.ui.wheel(r.cx(), r.cy() + 60.0, n);
            };
            match op {
                "look" => {
                    v.t_set_look(c, look);
                    Some(0.6)
                }
                "wait" => {
                    if !ready(v) {
                        return None;
                    }
                    Some(0.3)
                }
                "more" => {
                    v.t_act(c, "more");
                    Some(0.5)
                }
                "closemenu" => {
                    c.ui.close_menu();
                    Some(0.3)
                }
                "settings" => {
                    v.t_act(c, "settings");
                    Some(0.6)
                }
                "wheel3" => {
                    wheel(c, -3.0);
                    Some(0.6)
                }
                "wheel30" => {
                    wheel(c, -30.0);
                    Some(0.8)
                }
                "closesettings" => {
                    v.t_close_settings(c);
                    Some(0.4)
                }
                s => {
                    let p = format!("{out}\\sg_{w}_{look}_{}.png", &s[5..]);
                    util::log(&format!("grab {p}: {}", util::grab_window(c.hwnd, &p)));
                    Some(0.05)
                }
            }
        }
        "stillness" => {
            // with --show: in each look, every Settings switch and segmented choice is clicked like a mouse does;
            // the row's label area is compared with its resting pixels when pressed and twice mid-animation
            let looks = ["Halo", "Ink", "Neutral"];
            let out = util::arg("--out").unwrap_or_else(|| ".".into());
            let st = v.test.as_mut().unwrap();
            let (li, ci, ph) = (st.still.0, st.still.1, st.still.2);
            if li >= looks.len() {
                util::log(&format!("test stillness: worst label change over everything: {}", st.still_worst));
                return close(v, c);
            }
            let look = looks[li];
            let next = |v: &mut Viewer, ci: usize, ph: u32| {
                let s = v.test.as_mut().unwrap();
                s.still.1 = ci;
                s.still.2 = ph;
            };
            if ph == 0 {
                v.t_set_look(c, look);
                v.t_act(c, "settings");
                next(v, 0, 1);
                return Some(0.8);
            }
            let ctls = v.t_settings_controls(c.ui);
            if ci >= ctls.len() {
                v.t_close_settings(c);
                let s = v.test.as_mut().unwrap();
                s.still = (li + 1, 0, 0);
                return Some(0.5);
            }
            let (id, name, is_switch) = ctls[ci].clone();
            let sc = c.ui.scale;
            let r = c.ui.n(id).rect;
            // the label area of the row (switch: its text; segmented: the label column before it)
            let region = if is_switch {
                Rect::new(r.x + c.ui.theme.switch_w + 12.0, r.y, (r.w - c.ui.theme.switch_w - 12.0).max(1.0), r.h)
            } else {
                let row = c.ui.n(id).parent.unwrap_or(id);
                let first = c.ui.n(row).children.first().copied().unwrap_or(id);
                c.ui.n(first).rect
            };
            let (n_opts, sel) = if let Kind::Segmented { options, sel, .. } = &c.ui.n(id).kind { (options.len(), *sel) } else { (1, 0) };
            // after the first click the control shows the new choice: keep aiming at what was chosen before it
            let sel = if ph >= 3 { v.test.as_ref().unwrap().still_sel } else { sel };
            let target = if name == "Look" { sel } else { (sel + 1) % n_opts.max(1) };
            let pt = if is_switch { (r.x + c.ui.theme.switch_w / 2.0, r.cy()) } else { (r.x + r.w * (target as f32 + 0.5) / n_opts as f32, r.cy()) };
            let diff = |c: &Ctx, rest: &[u8], w: i32| -> u8 {
                let Some((px, gw, gh)) = util::grab_pixels(c.hwnd) else { return 255 };
                if gw != w {
                    return 255;
                }
                let (x0, y0) = ((region.x * sc) as i32, (region.y * sc) as i32);
                let (x1, y1) = (((region.r() * sc) as i32).min(gw), ((region.b() * sc) as i32).min(gh));
                let mut m = 0u8;
                for y in y0.max(0)..y1 {
                    for x in x0.max(0)..x1 {
                        let i = ((y * gw + x) * 4) as usize;
                        for k in 0..3 {
                            m = m.max(px[i + k].abs_diff(rest[i + k]));
                        }
                    }
                }
                m
            };
            match ph {
                1 => {
                    c.ui.ensure_visible(id);
                    next(v, ci, 2);
                    Some(0.6)
                }
                2 => {
                    let (px, w, _) = util::grab_pixels(c.hwnd).unwrap_or_default();
                    let s = v.test.as_mut().unwrap();
                    s.still_rest = (px, w);
                    s.still_sel = sel;
                    s.still_d.clear();
                    c.ui.mouse_move(pt.0, pt.1);
                    c.ui.mouse_down(pt.0, pt.1);
                    next(v, ci, 3);
                    Some(0.03)
                }
                3 | 4 | 5 | 6 => {
                    let (rest, w) = v.test.as_ref().unwrap().still_rest.clone();
                    let d = diff(c, &rest, w);
                    if ph == 4 && (!is_switch || name.starts_with("Fade") || name.starts_with("Ask")) {
                        let p = format!("{out}\\still_{look}_{}_mid.png", name.replace(' ', "_"));
                        util::grab_window(c.hwnd, &p);
                    }
                    v.test.as_mut().unwrap().still_d.push(d);
                    if ph == 3 {
                        c.ui.mouse_up(pt.0, pt.1);
                    }
                    next(v, ci, ph + 1);
                    Some(match ph { 3 => 0.04, 4 => 0.08, 5 => 0.25, _ => 0.05 })
                }
                _ => {
                    let s = v.test.as_mut().unwrap();
                    let ds = s.still_d.clone();
                    let sel = s.still_sel; // the choice before the test clicked (not the one it made)
                    let target = if name == "Look" { sel } else { (sel + 1) % n_opts.max(1) };
                    let worst = ds.iter().copied().max().unwrap_or(0);
                    s.still_worst = s.still_worst.max(worst);
                    util::log(&format!("test stillness {look} {name}: label change (max channel) pressed={} mid1={} mid2={} after={} -> {}", ds[0], ds[1], ds[2], ds[3], if worst <= 3 { "still" } else { "MOVED" }));
                    // put it back as it was (a second click on the switch; the old option)
                    let back = if is_switch { pt } else { (r.x + r.w * (sel as f32 + 0.5) / n_opts as f32, r.cy()) };
                    if is_switch || target != sel {
                        c.ui.mouse_move(back.0, back.1);
                        c.ui.mouse_down(back.0, back.1);
                        c.ui.mouse_up(back.0, back.1);
                    }
                    c.ui.set_hot_none();
                    next(v, ci + 1, 1);
                    Some(0.7)
                }
            }
        }
        "glow" => match step {
            1..=3 => {
                v.t_set_look(c, "Halo");
                v.t_set_glow(c, step - 1);
                Some(0.4)
            }
            _ => close(v, c),
        },
        "zoom" => match step {
            1 => {
                v.t_act(c, "actual");
                Some(0.5)
            }
            2 => {
                util::log(&format!("test zoom: actual size: label {}", v.t_zoom_text(c.ui)));
                Some(0.1)
            }
            3 => {
                if images::pending() > 0 {
                    return None;
                }
                let (n, _) = v.t_slots();
                util::log(&format!("test zoom: full picture loaded (slots {n})"));
                shot(c, "z1_actual");
                Some(0.3)
            }
            4 => {
                v.t_act(c, "fit");
                v.t_act(c, "rotate");
                Some(0.6)
            }
            5 => {
                shot(c, "z2_turned");
                util::log(&format!("test zoom: turned, label {}", v.t_zoom_text(c.ui)));
                v.t_act(c, "rotate");
                v.t_act(c, "rotate");
                v.t_act(c, "rotate");
                Some(0.6)
            }
            6 => {
                // the photo stored on its side (EXIF orientation 6) shows upright
                let n = v.t_files();
                for _ in 0..n {
                    if v.t_cur_name().contains("_side") {
                        break;
                    }
                    v.t_step(c, 1);
                }
                Some(0.5)
            }
            7 => {
                if !ready(v) {
                    return None;
                }
                shot(c, "z3_exif_upright");
                Some(0.3)
            }
            8 => {
                v.t_act(c, "zoommenu");
                Some(0.5)
            }
            9 => {
                shot(c, "z4_zoom_menu");
                Some(0.3)
            }
            _ => close(v, c),
        },
        "sleep" => match step {
            1 => {
                if images::pending() > 0 {
                    return None;
                }
                v.t_sleep(c, true);
                Some(1.0)
            }
            2 => {
                let (n, _) = v.t_slots();
                util::log(&format!("test sleep: asleep, {n} slots held"));
                v.t_sleep(c, false);
                Some(0.1)
            }
            3 => {
                if !ready(v) {
                    return None;
                }
                let (n, r) = v.t_slots();
                util::log(&format!("test sleep: awake again, {n} slots ({r} ready)"));
                Some(0.1)
            }
            _ => close(v, c),
        },
        "idle" => match step {
            // the bars fade like after the idle time, then 6 s of nothing: CPU and frames
            1 => {
                if images::pending() > 0 {
                    return None;
                }
                v.t_bars(c.ui, false);
                Some(2.0)
            }
            2 => {
                let t = v.test.as_mut().unwrap();
                t.threads = util::all_thread_cycles();
                crate::window::MSG_COUNTS.with(|m| m.borrow_mut().clear());
                t.c0 = util::cycles();
                t.p0 = c.gfx.stats.presents.load(std::sync::atomic::Ordering::Relaxed);
                t.t1 = anim::clock();
                Some(6.0)
            }
            3 => {
                let t = v.test.as_ref().unwrap();
                let secs = anim::clock() - t.t1;
                let cyc = util::cycles() - t.c0;
                let pres = c.gfx.stats.presents.load(std::sync::atomic::Ordering::Relaxed) - t.p0;
                util::log(&format!("test idle: bars faded, nothing moving: cpu={:.3}% of one core ({:.1} M cycles over {secs:.1} s), presents={pres}", cyc as f64 / 3.7e9 / secs * 100.0, cyc as f64 / 1e6));
                let now = util::all_thread_cycles();
                let mut d: Vec<(u64, String)> = now.iter().map(|(id, n, cy)| (cy - t.threads.iter().find(|x| x.0 == *id).map(|x| x.2).unwrap_or(0), format!("{id} {n}"))).filter(|x| x.0 > 0).collect();
                d.sort_by(|a, b| b.0.cmp(&a.0));
                crate::window::MSG_COUNTS.with(|m| {
                    let mut v: Vec<(u32, u32)> = m.borrow().iter().map(|(a, b)| (*a, *b)).collect();
                    v.sort_by(|a, b| b.1.cmp(&a.1));
                    util::log(&format!("test idle: window messages (0xFFFF0001 = pacer, 0xFFFF0002 = queue wakeups): {:?}", v.iter().take(10).map(|(a, b)| format!("{a:#x}x{b}")).collect::<Vec<_>>()));
                });
                for (cy, n) in d.iter().take(8) {
                    util::log(&format!("test idle: thread {n}: {:.1} M cycles", *cy as f64 / 1e6));
                }
                Some(0.1)
            }
            _ => close(v, c),
        },
        "turn" => match step {
            1 => {
                v.t_act(c, "rotate");
                Some(1.6)
            }
            2 => {
                if images::pending() > 0 {
                    return None;
                }
                shot(c, "t1_turn_saved");
                Some(0.4)
            }
            3 => {
                util::log(&format!("test turn: facts now: {:?}", v.t_names(1)));
                close(v, c)
            }
            _ => close(v, c),
        },
        "narrow" => {
            // run with --w 520 --h 440: every look at a narrow size
            let looks = ["Halo", "Ink", "Neutral"];
            let i = (step - 1) as usize;
            if i >= looks.len() * 6 {
                return close(v, c);
            }
            match i % 6 {
                0 => {
                    c.ui.close_menu();
                    v.t_set_look(c, looks[i / 6]);
                    Some(0.6)
                }
                1 => {
                    shot(c, &format!("n1_narrow_{}", looks[i / 6]));
                    Some(0.4)
                }
                2 => {
                    v.t_act(c, "more");
                    Some(0.5)
                }
                3 => {
                    shot(c, &format!("n2_narrow_more_{}", looks[i / 6]));
                    Some(0.4)
                }
                4 => {
                    if let Some(m) = c.ui.open_menu {
                        let r = c.ui.n(m).rect;
                        c.ui.wheel(r.cx(), r.cy(), -10.0);
                    }
                    Some(0.6)
                }
                _ => {
                    shot(c, &format!("n3_narrow_more_scrolled_{}", looks[i / 6]));
                    Some(0.4)
                }
            }
        }
        "watch" => match step {
            // in a scratch folder: a file appears, then disappears; then Delete (Recycle Bin, no question) on a scratch copy
            1 => {
                let cur = v.t_cur_path();
                let dir = cur.parent().unwrap().to_path_buf();
                let _ = std::fs::copy(&cur, dir.join("zz_new_file.jpg"));
                util::log(&format!("test watch: before {} files, copied one in", v.t_files()));
                Some(1.2)
            }
            2 => {
                util::log(&format!("test watch: after the copy {} files", v.t_files()));
                let dir = v.t_cur_path().parent().unwrap().to_path_buf();
                let _ = std::fs::remove_file(dir.join("zz_new_file.jpg"));
                Some(1.2)
            }
            3 => {
                util::log(&format!("test watch: after removing it {} files", v.t_files()));
                v.s.confirm_delete = false;
                let before = v.t_cur_name();
                v.t_act(c, "delete");
                util::log(&format!("test watch: deleted {before}, now on {} ({} files)", v.t_cur_name(), v.t_files()));
                Some(1.2)
            }
            4 => {
                util::log(&format!("test watch: a moment later {} files", v.t_files()));
                close(v, c)
            }
            _ => close(v, c),
        },
        "names" => {
            // every control of every look has a screen-reader name
            let looks = ["Halo", "Ink", "Neutral"];
            let i = (step - 1) as usize;
            if i >= looks.len() * 2 {
                return close(v, c);
            }
            if i % 2 == 0 {
                v.t_set_look(c, looks[i / 2]);
                return Some(0.4);
            }
            let mut missing = Vec::new();
            let mut n = 0;
            for (id, node) in c.ui.nodes.iter().enumerate() {
                if !c.ui.alive(id) {
                    continue;
                }
                let control = matches!(node.kind, Kind::Button { .. } | Kind::Slider { .. } | Kind::Dropdown { .. } | Kind::Segmented { .. } | Kind::Progress { .. } | Kind::Switch { .. });
                if !control {
                    continue;
                }
                n += 1;
                let label = match &node.kind { Kind::Button { label, .. } | Kind::Switch { label, .. } => label.clone(), _ => String::new() };
                if node.name.is_empty() && label.is_empty() {
                    missing.push(format!("{id}"));
                }
            }
            util::log(&format!("test names {}: {n} controls, without a name: {:?}", looks[i / 2], missing));
            Some(0.1)
        }
        "drop" => match step {
            1 => {
                // a file dropped on the window (a real WM_DROPFILES with an HDROP, as File Explorer sends it)
                let target = util::arg("--drop").unwrap_or_default();
                unsafe {
                    use windows::Win32::System::Memory::*;
                    let w: Vec<u16> = target.encode_utf16().chain([0, 0]).collect();
                    let head = std::mem::size_of::<windows::Win32::UI::Shell::DROPFILES>();
                    if let Ok(h) = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, head + w.len() * 2) {
                        let p = GlobalLock(h) as *mut u8;
                        let df = p as *mut windows::Win32::UI::Shell::DROPFILES;
                        (*df).pFiles = head as u32;
                        (*df).fWide = true.into();
                        std::ptr::copy_nonoverlapping(w.as_ptr() as *const u8, p.add(head), w.len() * 2);
                        let _ = GlobalUnlock(h);
                        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(c.hwnd), windows::Win32::UI::WindowsAndMessaging::WM_DROPFILES, windows::Win32::Foundation::WPARAM(h.0 as usize), windows::Win32::Foundation::LPARAM(0));
                    }
                }
                Some(1.0)
            }
            2 => {
                if !ready(v) {
                    return None;
                }
                util::log(&format!("test drop: now showing {} ({} files in its folder)", v.t_cur_name(), v.t_files()));
                close(v, c)
            }
            _ => close(v, c),
        },
        "bad" => {
            // walk the folder: every file either shows or says it can't, nothing hangs
            let n = v.t_files();
            let i = (step - 1) as usize;
            if i >= n * 2 {
                return close(v, c);
            }
            if i % 2 == 0 {
                if i > 0 {
                    v.t_step(c, 1);
                }
                Some(0.7)
            } else {
                util::log(&format!("test bad: {} -> {}", v.t_cur_name(), if v.t_shown_is_cur() { "shown" } else { "can't show" }));
                shot(c, &format!("b{}", i / 2));
                Some(0.3)
            }
        }
        "gif" => match step {
            1 => Some(1.0),
            2..=6 => {
                util::log(&format!("test gif: {} frames held, picture id on stage {}", v.t_gif_frames(), v.t_stage_id(c.ui)));
                if step == 3 {
                    shot(c, "g1_frame");
                }
                Some(0.33)
            }
            7 => {
                v.t_step(c, 1);
                Some(0.6)
            }
            8 => {
                util::log(&format!("test gif: after switching to {}: {} frames held", v.t_cur_name(), v.t_gif_frames()));
                close(v, c)
            }
            _ => close(v, c),
        },
        "order" => {
            util::log(&format!("test order: first files: {:?}", v.t_names(8)));
            close(v, c)
        }
        "inactive" => match step {
            1 => {
                if images::pending() > 0 {
                    return None;
                }
                v.t_inactive(c, true);
                Some(0.5)
            }
            2 => {
                util::log(&format!("test inactive: trimmed, {:?} slots (held, ready)", v.t_slots()));
                v.t_inactive(c, false);
                Some(0.1)
            }
            3 => {
                if images::pending() > 0 {
                    return None;
                }
                util::log(&format!("test inactive: active again, {:?} slots", v.t_slots()));
                close(v, c)
            }
            _ => close(v, c),
        },
        "momentum" => {
            // zoomed in, a quick flick to the left (6 moves 16 ms apart), then release: the picture glides on and settles
            let r = c.ui.n(c.ui.root).rect;
            let (cx, cy) = (r.cx(), r.cy());
            match step {
                1 => {
                    v.t_act(c, "zoomin");
                    v.t_act(c, "zoomin");
                    v.t_act(c, "zoomin");
                    Some(0.6)
                }
                2 => {
                    let took = crate::window::App::drag_begin(v, c, cx, cy, 1);
                    util::log(&format!("test momentum: drag taken {took}, pan {:?}", v.t_pan(c.ui)));
                    Some(0.016)
                }
                3..=8 => {
                    crate::window::App::drag_move(v, c, cx - (step as f32 - 2.0) * 20.0, cy);
                    Some(0.016)
                }
                9 => {
                    util::log(&format!("test momentum: at release pan {:?}", v.t_pan(c.ui)));
                    crate::window::App::drag_end(v, c, cx - 120.0, cy);
                    Some(0.1)
                }
                10..=14 => {
                    util::log(&format!("test momentum: +{} ms pan {:?}", (step - 9) * 100, v.t_pan(c.ui)));
                    Some(0.1)
                }
                _ => close(v, c),
            }
        }
        "fastchange" => match step {
            // two quick changes of a crossfaded setting: the newest wins
            1 => {
                v.t_set_look(c, "Halo");
                Some(0.5)
            }
            2 => {
                v.t_change_glow(c, 2);
                v.t_change_glow(c, 0);
                Some(0.8)
            }
            _ => {
                util::log(&format!("test fastchange: glow is {} (asked Full then Off: should be 0), theme glow {}", v.s.glow, c.ui.theme.glow));
                close(v, c)
            }
        },
        "mem" => match step {
            1 => Some(8.0),
            _ => close(v, c),
        },
        "settings" => {
            for l in crate::settings::self_test() {
                util::log(&format!("test settings: {l}"));
            }
            close(v, c)
        }
        "lookgrab" => {
            // every look as the screen composes it (PrintWindow of the shown window: DirectComposition layers, glass and
            // the video included), at the scale given by --scale: rest, menu, video, Settings, the Custom look page
            let looks = v.test.as_ref().unwrap().looks.clone();
            let per_look: &[&str] = &["look", "wait", "pause", "grab rest", "more", "pause", "grab menu", "closemenu", "video", "wait", "pause", "pause", "grab video", "next", "wait", "settings", "pause", "grab settings", "page1", "pause", "grab custom", "page0", "closesettings"];
            let i = (step - 1) as usize;
            if i >= per_look.len() * looks.len() {
                return close(v, c);
            }
            let (look, op) = (looks[i / per_look.len()], per_look[i % per_look.len()]);
            let sc = util::arg("--scale").unwrap_or_else(|| "1".into());
            match op {
                "look" => v.t_set_look(c, look),
                "wait" => {
                    if !ready(v) {
                        return None;
                    }
                }
                "more" => v.t_act(c, "more"),
                "closemenu" => c.ui.close_menu(),
                "video" => {
                    for _ in 0..v.t_files() {
                        if v.t_cur_name().ends_with(".mp4") {
                            break;
                        }
                        v.t_step(c, -1);
                    }
                }
                "next" => v.t_step(c, 1),
                "settings" => v.t_act(c, "settings"),
                "page1" => v.t_settings_page(c, 1),
                "page0" => v.t_settings_page(c, 0),
                "closesettings" => v.t_close_settings(c),
                s if s.starts_with("grab ") => grab(v, c, &format!("g_{}_{look}_{sc}", &s[5..])),
                _ => {}
            }
            Some(0.35)
        }
        "importdlg" => {
            // run with --ask-import: the preview dialog of a .fvlook, then "Use it"
            let ops: &[&str] = &["look", "pause", "shot i1_dialog", "ed answer 0", "pause", "shot i2_used", "end"];
            match ops.get((step - 1) as usize).copied().unwrap_or("end") {
                "look" => v.t_set_look(c, "Custom"),
                "end" => return close(v, c),
                s if s.starts_with("shot ") => shot(c, &s[5..]),
                s if s.starts_with("ed ") => {
                    let r = v.t_ed(c, &s[3..]);
                    util::log(&format!("test importdlg: {} -> {r}", &s[3..]));
                }
                _ => {}
            }
            Some(0.6)
        }
        "editor" => {
            // the Custom look editor driven through its own events (a sample look imported first), shots on the way
            let ops: &[&str] = &[
                "look", "settings", "wait", "ed page 1", "shot e1_page", "ed swatch0", "shot e2_picker", "ed pad 0.2 0.15", "ed pad 0.7 0.3", "ed padend", "shot e3_dragged",
                "ed undo", "shot e4_undo", "ed redo", "ed close", "ed hover0", "pause", "shot e5_flash", "ed search pitch", "shot e6_search", "ed search loop", "ed search dark",
                "ed search zzqx", "ed page 0", "shot e7_picker_page", "ed swatch0x", "end",
            ];
            let i = (step - 1) as usize;
            let op = ops.get(i).copied().unwrap_or("end");
            match op {
                "look" => v.t_set_look(c, "Custom"),
                "settings" => v.t_act(c, "settings"),
                "wait" | "pause" => {}
                "end" => return close(v, c),
                s if s.starts_with("shot ") => shot(c, &s[5..]),
                s if s.starts_with("ed ") => {
                    let r = v.t_ed(c, &s[3..]);
                    util::log(&format!("test editor: {} -> {r}", &s[3..]));
                }
                _ => {}
            }
            Some(0.5)
        }
        "idle" => {
            // stays open (shown) for --hold seconds: a target for real-screen tests (the eyedropper's other window)
            let hold = util::arg("--hold").and_then(|s| s.parse::<f64>().ok()).unwrap_or(20.0);
            if step == 1 {
                return Some(hold);
            }
            close(v, c)
        }
        "railtip" => {
            // Settings at a medium width (icon-only rail): point at the third rail row, its name shows beside it
            match step {
                1 => {
                    v.t_act(c, "settings");
                    Some(0.6)
                }
                2 => {
                    let r = v.t_rail_rect(c.ui);
                    match r {
                        Some(r) => {
                            let (x, y) = (r.cx(), r.y + 40.0 * 2.5);
                            c.ui.mouse_move(x - 1.0, y - 30.0);
                            c.ui.mouse_move(x, y);
                            util::log(&format!("test railtip: rail {:.0}x{:.0} at {:.0},{:.0}; pointed at {x:.0},{y:.0}", r.w, r.h, r.x, r.y));
                        }
                        None => util::log("test railtip: no rail"),
                    }
                    Some(0.6)
                }
                3 => {
                    c.ui.timers();
                    Some(0.3)
                }
                4 => {
                    grab(v, c, "rt_tip");
                    util::log(&format!("test railtip: tooltip shown = {}", c.ui.t_tip_text().unwrap_or_default()));
                    Some(0.2)
                }
                _ => close(v, c),
            }
        }
        "eyeclose" => {
            // READINESS S16 (real screen: the hook is global): the window closes while the eyedropper waits; the log
            // must say the hook was let go (--eye-hook-old: it isn't, the control)
            match step {
                1 => {
                    v.t_set_look(c, "Custom");
                    Some(0.6)
                }
                2 => {
                    v.t_act(c, "settings");
                    Some(0.6)
                }
                3 => {
                    v.t_ed(c, "page 1");
                    Some(0.6)
                }
                4 => {
                    v.t_ed(c, "swatch0");
                    Some(0.5)
                }
                5 => {
                    let r = v.t_ed(c, "eyestart");
                    util::log(&format!("test eyeclose: the eyedropper waits ({r}, waiting={}); the window closes now", v.t_eyedropping()));
                    Some(0.2)
                }
                _ => {
                    c.acts.push(Act::Close);
                    Some(10.0)
                }
            }
        }
        "eyeout" => {
            // real screen: the colour picker's eyedropper waits; a click into ANOTHER window (the probe's) is taken by
            // the hook, never reaching that window; the colour there becomes the accent
            match step {
                1 => {
                    v.t_set_look(c, "Custom");
                    Some(0.6)
                }
                2 => {
                    v.t_act(c, "settings");
                    Some(0.6)
                }
                3 => {
                    v.t_ed(c, "page 1");
                    Some(0.6)
                }
                4 => {
                    v.t_ed(c, "swatch0");
                    Some(0.5)
                }
                5 => {
                    let r = v.t_ed(c, "eyestart");
                    util::log(&format!("test eyeout: waiting for a click outside -> {r}"));
                    if let Some(t) = v.test.as_mut() {
                        t.t1 = anim::clock();
                    }
                    Some(0.1)
                }
                _ => {
                    let (t1, waiting) = (v.test.as_ref().unwrap().t1, v.t_eyedropping());
                    if waiting && anim::clock() - t1 < 25.0 {
                        return Some(0.1);
                    }
                    let r = v.t_ed(c, "none");
                    util::log(&format!("test eyeout: done (still waiting={waiting}) -> {r}"));
                    close(v, c)
                }
            }
        }
        "ctx" => {
            // the right-click menu alone, then after another menu was closed (audit: missing in most looks)
            let looks = v.test.as_ref().unwrap().looks.clone();
            let per: &[&str] = &["look", "wait", "pause", "context", "pause", "grab c1", "closemenu", "pause", "more", "pause", "closemenu", "context", "pause", "grab c2", "closemenu"];
            let i = (step - 1) as usize;
            if i >= per.len() * looks.len() {
                return close(v, c);
            }
            let (look, op) = (looks[i / per.len()], per[i % per.len()]);
            match op {
                "look" => v.t_set_look(c, look),
                "wait" => {
                    if !ready(v) {
                        return None;
                    }
                }
                "context" => {
                    v.t_context(c);
                    util::log(&format!("test ctx: {look} open_menu={:?}", c.ui.open_menu));
                }
                "more" => v.t_act(c, "more"),
                "closemenu" => c.ui.close_menu(),
                s if s.starts_with("grab ") => grab(v, c, &format!("{}_{look}", &s[5..])),
                _ => {}
            }
            Some(if op == "pause" { 0.3 } else { 0.05 })
        }
        "audit" => {
            // the full design audit: every screen of every look (--looks), grabbed as composed (PrintWindow), named
            // a<NN>_<screen>_<look>.png; size and scale come from --w / --h / --scale, dark / light from the settings
            let looks = v.test.as_ref().unwrap().looks.clone();
            let per_look: &[&str] = &[
                "look", "goto a_photo", "wait", "pause", "grab 01rest", "goto b_bright", "wait", "pause", "grab 01bright", "goto a_photo", "wait",
                "more", "pause", "grab 02menu", "closemenu", "context", "pause", "grab 03context", "closemenu",
                "info", "pause", "grab 04info", "info", "delete", "pause", "grab 05dialog", "closedialog", "toast", "pause", "grab 06toast",
                "zoommenu", "pause", "grab 07zoommenu", "closemenu", "goto .mp4", "wait", "pause", "pause", "grab 08video", "videomore", "pause", "grab 09vmenu", "closemenu",
                "speed", "pause", "grab 10speed", "speed", "volume", "pause", "grab 11volume", "mini", "pause", "pause", "grab 12mini", "mini", "pause",
                "full", "pause", "pause", "grab 13full", "full", "pause", "settings", "pause", "pause", "grab 14setvideo", "closesettings",
                "goto .mp3", "wait", "pause", "pause", "grab 13song", "goto a_photo", "wait",
                "settings", "pause", "grab 15set_appearance", "page 1", "pause", "grab 16set_custom", "page 3", "pause", "grab 17set_viewing", "page 4", "pause",
                "grab 18set_videos", "page 6", "pause", "grab 19set_mouse", "page 7", "pause", "grab 20set_speed", "page 8", "pause", "grab 21set_about",
                "ed search loop", "pause", "grab 22search", "ed search zzqx", "pause", "grab 23empty", "ed page 1", "ed swatch0", "pause", "grab 24picker", "ed close",
                // phase 4a: Buttons (the bar editor with the real bars behind it), Keyboard, the grid, the strip, the
                // right-click menu with a side menu, the edit mode
                "page 2", "setscroll 0", "pause", "grab 25set_buttons", "setscroll 900", "pause", "grab 26set_buttons_low", "setscroll 1e6", "pause", "grab 27set_menus", "page 5", "setscroll 0", "pause", "grab 28set_keyboard",
                "ed page 0", "closesettings", "pause",
                "grid", "pause", "pause", "grab 30grid", "gridnames 1", "gridsize 0", "pause", "pause", "grab 31grid_small_names", "gridsize 2", "pause", "pause", "grab 32grid_large",
                "gridsearch zzqx", "pause", "grab 33grid_empty", "gridsearch ", "gridsize 1", "gridnames 0", "grid", "pause",
                "strip", "pause", "pause", "pause", "grab 34strip", "goto .mp4", "wait", "pause", "pause", "pause", "grab 35strip_video",
                "context", "pause", "subopen", "pause", "pause", "grab 36context_side", "closemenu", "strip", "goto a_photo", "wait", "pause",
                "edit", "pause", "pause", "pause", "pause", "pause", "pause", "pause", "pause", "grab 37edit", "editmenu", "pause", "pause", "grab 39edit_menu", "closemenu", "editbars", "pause", "pause", "grab 40edit_bars_menu", "closemenu", "editpanel", "pause", "pause", "grab 41edit_panel", "editesc", "editfold", "pause", "grab 42edit_folded", "editfold", "pause", "editdrag", "pause", "pause", "grab 38edit_drag", "editend", "pause",
            ];
            // --seq long (tests\media_long): long, spaced and unbroken file names in every view that shows one
            let long: &[&str] = &[
                "look", "goto Holiday", "wait", "pause", "grab L01spaced", "info", "pause", "grab L02info", "info",
                "goto IMG_", "wait", "pause", "grab L03unbroken", "context", "pause", "grab L04context", "closemenu",
                "more", "pause", "grab L05menu", "closemenu", "toastname", "pause", "grab L06toast",
                "goto SnapInsta", "wait", "pause", "pause", "grab L07video", "resume", "pause", "grab L08resume", "info", "pause", "grab L09vinfo", "info",
                "mini", "pause", "pause", "grab L10mini", "mini", "pause", "full", "pause", "pause", "grab L11full", "full", "pause",
                "settings", "pause", "pause", "grab L12settings", "closesettings", "pause",
                "goto A really", "wait", "pause", "pause", "grab L13song", "goto zzz_broken", "pause", "pause", "grab L14failed",
                "goto Holiday", "wait", "pause",
                // phase 4a: long names under the grid's tiles (cut with "..." inside their tile), in the grid's header
                // count, in the strip's tooltips, and the bar editor's rows
                "grid", "gridnames 1", "pause", "pause", "grab L15grid_names", "gridsize 0", "pause", "pause", "grab L16grid_small", "gridsearch holiday family", "pause", "grab L17grid_search",
                "gridsearch ", "gridsize 1", "gridnames 0", "grid", "pause", "strip", "pause", "pause", "pause", "grab L18strip", "strip",
                "settings", "page 2", "pause", "grab L19buttons", "closesettings", "edit", "pause", "pause", "grab L20edit", "editend", "pause",
            ];
            // --seq new: only phase 4a's screens (a quick pass after a change to one of them)
            let new4a: &[&str] = &[
                "look", "goto a_photo", "wait", "pause",
                "settings", "page 2", "setscroll 0", "pause", "grab 25set_buttons", "setscroll 900", "pause", "grab 26set_buttons_low", "setscroll 1e6", "pause", "grab 27set_menus",
                "page 5", "setscroll 0", "pause", "grab 28set_keyboard", "page 6", "setscroll 0", "pause", "grab 29set_mouse", "ed page 0", "closesettings", "pause",
                "grid", "pause", "pause", "grab 30grid", "gridnames 1", "gridsize 0", "pause", "pause", "grab 31grid_small_names", "gridsize 2", "pause", "pause", "grab 32grid_large",
                "gridsearch zzqx", "pause", "grab 33grid_empty", "gridsearch ", "gridsize 1", "gridnames 0", "grid", "pause",
                "strip", "pause", "pause", "pause", "pause", "grab 34strip", "goto .mp4", "wait", "pause", "pause", "pause", "grab 35strip_video",
                "context", "pause", "subopen", "pause", "pause", "grab 36context_side", "closemenu", "strip", "goto a_photo", "wait", "pause", "pause", "pause", "pause",
                "edit", "pause", "pause", "pause", "pause", "pause", "pause", "pause", "pause", "grab 37edit", "editmenu", "pause", "pause", "grab 39edit_menu", "closemenu", "editbars", "pause", "pause", "grab 40edit_bars_menu", "closemenu", "editpanel", "pause", "pause", "grab 41edit_panel", "editesc", "editfold", "pause", "grab 42edit_folded", "editfold", "pause", "editdrag", "pause", "pause", "grab 38edit_drag", "editend", "pause",
            ];
            let per_look = match util::arg("--seq").as_deref() {
                Some("long") => long,
                Some("new") => new4a,
                _ => per_look,
            };
            let i = (step - 1) as usize;
            if i >= per_look.len() * looks.len() {
                return close(v, c);
            }
            let (look, op) = (looks[i / per_look.len()], per_look[i % per_look.len()]);
            match op {
                "look" => v.t_set_look(c, look),
                "wait" => {
                    if !ready(v) {
                        return None;
                    }
                }
                "pause" => {}
                "more" | "info" | "delete" | "zoommenu" | "videomore" | "speed" | "mini" | "full" | "settings" | "grid" => v.t_act(c, op),
                "strip" => {
                    v.t_do(c, "strip");
                }
                "subopen" => {
                    use windows::Win32::UI::Input::KeyboardAndMouse::*;
                    for k in [VK_END, VK_UP, VK_UP, VK_RIGHT] {
                        c.ui.key_down(k.0, false, false);
                    }
                }
                "edit" => v.t_edit_start(c),
                "editdrag" => v.t_edit_drag_demo(c),
                "editmenu" | "editpanel" => {
                    // the right-click menu of a button on a bar; "editpanel": on to that bar's buttons panel
                    // (a narrow window may have none of these buttons: then the first bar itself)
                    let at = ["Rotate right", "Delete", "Copy", "Open", "Info", "File info", "Fit", "Full screen", "Slideshow", "More"].iter().find_map(|n| v.t_button_rect(c.ui, n)).or(v.t_pills(c.ui).first().map(|p| p.1));
                    if let Some(r) = at {
                        v.t_edit_context(c, r.cx(), r.cy());
                        if op == "editpanel" {
                            v.t_edit_pick(c, fvlang::t("edit.buttons"));
                        }
                    }
                }
                "editbars" => {
                    if let Some((x, y)) = crate::vtest_edit::free_point(v, c.ui) {
                        v.t_edit_context(c, x, y);
                    }
                }
                "editesc" => {
                    // (Esc closes the panel; with none open it would leave the mode)
                    if v.t_edit_panel(c.ui).is_some() {
                        v.t_key(c, windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE.0, false, false);
                    }
                }
                "editfold" => {
                    if let Some(b) = crate::vtest_bars::find(c.ui, "Collapse").or(crate::vtest_bars::find(c.ui, "Expand")) {
                        c.ui.activate(b);
                    }
                }
                "editend" => {
                    v.t_key(c, windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE.0, false, false);
                }
                s if s.starts_with("gridnames ") => v.t_grid_names(c, &s[10..] == "1"),
                s if s.starts_with("gridsize ") => v.t_grid_size(c, s[9..].parse().unwrap_or(1)),
                s if s.starts_with("gridsearch ") => v.t_grid_search(c, s[11..].trim()),
                s if s.starts_with("setscroll ") => v.t_settings_scroll(c, s[10..].parse().unwrap_or(0.0)),
                "context" => {
                    v.t_context(c);
                    util::log(&format!("test audit: context {look}: open_menu={:?} rect={:?}", c.ui.open_menu, c.ui.open_menu.map(|m| c.ui.n(m).rect)));
                }
                "closemenu" => c.ui.close_menu(),
                "closedialog" => v.t_close_dialog(c),
                "closesettings" => v.t_close_settings(c),
                "toast" => c.ui.toast("File copied", '\u{E73E}'),
                "toastname" => {
                    let n = v.t_cur_name();
                    c.ui.toast(&format!("{} is in the Recycle Bin", crate::files::short_name(&n, 30)), '\u{E74D}')
                }
                "resume" => v.t_resume(c, 79.0),
                "volume" => v.t_volume(c, 0.6, false),
                "video" => {
                    for _ in 0..v.t_files() {
                        if v.t_cur_name().ends_with(".mp4") {
                            break;
                        }
                        v.t_step(c, -1);
                    }
                }
                s if s.starts_with("goto ") => {
                    // forward to the first file whose name has this in it (a_photo, .mp4 ...)
                    let want = &s[5..];
                    for _ in 0..v.t_files() {
                        if v.t_cur_name().contains(want) {
                            break;
                        }
                        v.t_step(c, 1);
                    }
                }
                s if s.starts_with("page ") => v.t_settings_page(c, s[5..].parse().unwrap_or(0)),
                s if s.starts_with("ed ") => {
                    v.t_ed(c, &s[3..]);
                }
                s if s.starts_with("grab ") => {
                    if s.contains("03context") {
                        let m = c.ui.open_menu;
                        let info = m.map(|m| { let n = c.ui.n(m); (n.shown, n.layer.as_ref().map(|l| (l.opacity.get(), l.closing, l.dirty)), n.rect, n.parent) });
                        util::log(&format!("test audit: at grab {look}: open_menu={m:?} {info:?} overlay={}", c.ui.overlay));
                    }
                    grab(v, c, &format!("a{}_{look}", &s[5..]))
                }
                _ => {}
            }
            Some(if op == "pause" { 0.55 } else { 0.08 })
        }
        "wheel" => {
            // the wheel never reaches the viewer behind an overlay (Settings and its pages / picker / search, menus,
            // the right-click menu, a dialog, the Info pane, the speed popup, the "Resumed at" card, the mini player's
            // menu): each one is wheeled up and down at several points, then the file, volume, zoom and speed must be
            // as before. A first check wheels the bare picture: that must switch the file (the injection works).
            let looks = v.test.as_ref().unwrap().looks.clone();
            let per_look: &[&str] = &[
                "look", "goto a_photo", "wait", "pause", "bare", "goto a_photo", "wait", "pause",
                "settings", "pause", "W settings", "page 6", "pause", "W about", "page 2", "pause", "W viewing", "page 1", "pause", "W custom",
                "ed swatch0", "pause", "W picker", "ed close", "ed search loop", "pause", "W search", "ed search zzqx", "pause", "W empty",
                "ed page 0", "closesettings", "pause",
                "more", "pause", "W menu", "closemenu", "context", "pause", "W context", "closemenu",
                "info", "pause", "P info", "info", "pause", "delete", "pause", "W dialog", "closedialog", "pause",
                "goto .mp4", "wait", "pause", "pause", "speed", "pause", "W speed", "speed", "pause", "mutewheel", "pause", "volpop", "pause", "pause", "pause", "pause", "pause", "pause", "pause", "pause", "pause", "resume", "pause", "P resume",
                "mini", "pause", "pause", "context", "pause", "W minictx", "closemenu", "mini", "pause",
                "goto a_photo", "wait", "pause",
            ];
            let i = (step - 1) as usize;
            if i >= per_look.len() * looks.len() {
                let bad = v.test.as_ref().unwrap().mark;
                util::log(&format!("test wheel: {} -> {}", if bad == 0 { "every overlay kept the wheel" } else { "FAILED" }, bad));
                return close(v, c);
            }
            let (look, op) = (looks[i / per_look.len()], per_look[i % per_look.len()]);
            let (w, h) = (c.ui.w, c.ui.h);
            match op {
                "look" => v.t_set_look(c, look),
                "wait" => {
                    if !ready(v) {
                        return None;
                    }
                }
                "pause" => {}
                "more" | "info" | "delete" | "speed" | "mini" | "settings" => v.t_act(c, op),
                "context" => v.t_context(c),
                "closemenu" => c.ui.close_menu(),
                "closedialog" => v.t_close_dialog(c),
                "closesettings" => v.t_close_settings(c),
                "resume" => v.t_resume(c, 3.0),
                "mutewheel" => {
                    // the wheel on the mute button still sets the volume (two notches: the popup opens after the first)
                    let before = v.t_wheel_state(c);
                    let ok = match v.t_mute_rect(c) {
                        Some(r) => {
                            v.t_wheel(c, r.cx(), r.cy(), -1.0);
                            v.t_wheel(c, r.cx(), r.cy(), -1.0);
                            v.t_wheel_state(c) != before
                        }
                        None => true,
                    };
                    if !ok {
                        v.test.as_mut().unwrap().mark += 1;
                    }
                    util::log(&format!("test wheel: {look} mute button wheel sets the volume: {} ({before} -> {})", if ok { "ok" } else { "FAILED" }, v.t_wheel_state(c)));
                }
                "volpop" => {
                    // (round 4, 6 Dec 2026: the volume NUMBER no longer owns the wheel: as soon as the mouse
                    // has left the volume control, the wheel must switch videos straight away) 0.45 s after the
                    // mute button's wheel, the number may still show: the wheel on the picture switches the file
                    let before = v.t_cur_name();
                    let shows = v.t_vol_pop_rect(c.ui).is_some();
                    v.t_wheel(c, w * 0.25, h * 0.3, -1.0);
                    let after = v.t_cur_name();
                    let ok = before != after || v.vid_mini();
                    if !ok {
                        v.test.as_mut().unwrap().mark += 1;
                    }
                    util::log(&format!("test wheel: {look} off the volume (its number {}): the wheel switches: {} ({before} -> {after})", if shows { "still showing" } else { "gone" }, if ok { "ok" } else { "FAILED" }));
                    if before != after {
                        v.t_step(c, -1);
                    }
                }
                "bare" => {
                    // the control: nothing open, the wheel over the picture switches the file
                    let before = v.t_cur_name();
                    v.t_wheel(c, w * 0.5, h * 0.45, -1.0);
                    let after = v.t_cur_name();
                    let ok = before != after;
                    if !ok {
                        v.test.as_mut().unwrap().mark += 1;
                    }
                    util::log(&format!("test wheel: {look} bare picture switches: {} ({before} -> {after})", if ok { "ok" } else { "FAILED" }));
                }
                s if s.starts_with("goto ") => {
                    let want = &s[5..];
                    for _ in 0..v.t_files() {
                        if v.t_cur_name().contains(want) {
                            break;
                        }
                        v.t_step(c, 1);
                    }
                }
                s if s.starts_with("page ") => v.t_settings_page(c, s[5..].parse().unwrap_or(0)),
                s if s.starts_with("ed ") => {
                    v.t_ed(c, &s[3..]);
                }
                s if s.starts_with("W ") || s.starts_with("P ") => {
                    let what = &s[2..];
                    // points: all over the window (W), or on the card itself (P: the Info pane, the resume card)
                    let pts: Vec<(f32, f32)> = if s.starts_with("P ") {
                        match v.t_card_rect(c, what) {
                            Some(r) => vec![(r.cx(), r.y + 12.0), (r.cx(), r.cy()), (r.cx(), r.b() - 8.0), (r.x + 10.0, r.cy())],
                            None => {
                                util::log(&format!("test wheel: {look} {what}: no card"));
                                v.test.as_mut().unwrap().mark += 1;
                                vec![]
                            }
                        }
                    } else {
                        vec![(w * 0.5, h * 0.5), (w * 0.5, 24.0), (40.0, h * 0.5), (w - 40.0, h * 0.5), (w * 0.5, h - 30.0), (w * 0.25, h * 0.3), (w * 0.75, h * 0.75)]
                    };
                    let before = v.t_wheel_state(c);
                    for &(x, y) in &pts {
                        for n in [1.0, -1.0, 3.0, -3.0, -1.0] {
                            v.t_wheel(c, x, y, n);
                        }
                    }
                    let after = v.t_wheel_state(c);
                    let ok = before == after;
                    if !ok {
                        v.test.as_mut().unwrap().mark += 1;
                    }
                    util::log(&format!("test wheel: {look} {what}{}: {} ({} points){}", if v.vid_mini() { " (mini)" } else { "" }, if ok { "ok" } else { "FAILED" }, pts.len(), if ok { String::new() } else { format!(" {before} -> {after}") }));
                }
                _ => {}
            }
            Some(if op == "pause" { 0.45 } else { 0.08 })
        }
        "flash" => {
            // the Custom look editor's highlight: one flash when a colour row is pointed at, frames counted, then
            // the same row again (no second flash) and another row (a new one)
            let st = c.gfx.stats.clone();
            use std::sync::atomic::Ordering::Relaxed;
            match step {
                1 => {
                    v.t_set_look(c, "Custom");
                    Some(0.4)
                }
                2 => {
                    v.t_act(c, "settings");
                    Some(0.6)
                }
                3 => {
                    v.t_ed(c, "page 1");
                    Some(0.8)
                }
                4 => {
                    let t = v.test.as_mut().unwrap();
                    t.p0 = st.presents.load(Relaxed);
                    t.c0 = st.draw_us.load(Relaxed);
                    t.t1 = anim::clock();
                    t.mark = 0;
                    let r = v.t_ed(c, "hover0");
                    util::log(&format!("test flash: hover0 -> {r}"));
                    Some(0.0)
                }
                _ => {
                    let (on, k) = v.t_flash();
                    let t = v.test.as_mut().unwrap();
                    let el = anim::clock() - t.t1;
                    let (p0, c0) = (t.p0, t.c0);
                    if t.mark == 0 && el < 1.0 {
                        util::log(&format!("test flash: t={:.0} ms on={on} k={k:.2}", el * 1000.0));
                        if (0.1..0.14).contains(&el) {
                            shot(c, "f1_peak");
                        }
                        return Some(0.025);
                    }
                    if t.mark == 0 {
                        let pres = st.presents.load(Relaxed) - p0;
                        let us = st.draw_us.load(Relaxed) - c0;
                        util::log(&format!("test flash: over after 1 s: on={on} presents={pres} draw per present={:.2} ms", us as f64 / 1000.0 / pres.max(1) as f64));
                        shot(c, "f2_after");
                        t.mark = 1;
                        let r = v.t_ed(c, "hover0");
                        util::log(&format!("test flash: same row again -> {r}"));
                        return Some(0.15);
                    }
                    if t.mark == 1 {
                        util::log(&format!("test flash: same row, 150 ms later: on={on} (want false)"));
                        t.mark = 2;
                        let r = v.t_ed(c, "hover1");
                        util::log(&format!("test flash: another row -> {r}"));
                        return Some(0.1);
                    }
                    if t.mark == 2 {
                        util::log(&format!("test flash: another row, 100 ms later: on={on} k={k:.2} (want true)"));
                        t.mark = 3;
                        return Some(0.8);
                    }
                    util::log(&format!("test flash: end on={on}"));
                    close(v, c)
                }
            }
        }
        "lookfiles" => {
            let text = util::arg("--fvlook").and_then(|p| std::fs::read(p).ok()).map(|b| String::from_utf8_lossy(&b).into_owned());
            for l in crate::looks::self_test(text.as_deref()) {
                util::log(&format!("test {l}"));
            }
            close(v, c)
        }
        "open" => {
            let _ = c.ui.n(c.ui.root);
            if let Some(t) = v.test.as_mut() {
                t.mark += 1;
            }
            close(v, c)
        }
        _ => {
            util::log(&format!("test {name}: unknown"));
            close(v, c)
        }
    }
}

#[allow(dead_code)]
fn image_id(c: &Ctx, stage: usize) -> u32 {
    if let Kind::Image { id, .. } = &c.ui.n(stage).kind { *id } else { 0 }
}

// ------------------------------------------------------------------ phase 2: the player
static PT: std::sync::Mutex<(f64, f64, u64)> = std::sync::Mutex::new((0.0, 0.0, 0));

fn pstats(v: &Viewer, what: &str) {
    let Some(p) = v.t_player() else {
        util::log(&format!("test play {what}: no player"));
        return;
    };
    let (pres, skip, late, dec, open_ms, first_ms, vbl) = p.stats();
    let h = p.heard();
    let snd = p.sound_state(|s| format!("tracks {} queued {:.0} ms starves {} restarts {} level {:.3} err {:?}", s.tracks, s.queued * 1000.0, s.starves, s.restarts, s.level, s.error)).unwrap_or("no sound".into());
    util::log(&format!(
        "test play {what}: pos {:.3} s / {:.2} s playing {} | pictures presented {pres} skipped {skip} late {late} decoded {dec}, vblanks {vbl}, opened {open_ms:.0} ms, first picture {first_ms:.0} ms | heard {} | {snd}",
        p.position(),
        p.duration(),
        p.playing(),
        h.map(|h| format!("c {:.3} t {:.3} rate {:.2} sounding {} ver {}", h.c, h.t, h.rate, h.sounding, h.ver)).unwrap_or("-".into())
    ));
}

fn grab(v: &Viewer, c: &mut Ctx, n: &str) {
    if !lint_here(c, n) {
        return;
    }
    let out = util::arg("--out").unwrap_or_else(|| ".".into());
    let p = format!("{out}\\{n}.png");
    let ok = util::grab_window(windows::Win32::Foundation::HWND(v.t_hwnd() as _), &p);
    util::log(&format!("test play: grab {p} {ok}"));
}

fn mark_rate(v: &Viewer) {
    if let Some(p) = v.t_player() {
        *PT.lock().unwrap() = (p.position(), anim::clock(), p.stats().0);
    }
}

fn rate(v: &Viewer, what: &str) {
    let Some(p) = v.t_player() else { return };
    let (t0, w0, n0) = *PT.lock().unwrap();
    let (t1, w1, n1) = (p.position(), anim::clock(), p.stats().0);
    let dt = (w1 - w0).max(1e-6);
    util::log(&format!("test play {what}: moved {:.3} s in {:.3} s = {:.3}x, {:.1} pictures/s", t1 - t0, dt, (t1 - t0) / dt, (n1 - n0) as f64 / dt));
}

fn play_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    match step {
        1 => {
            let Some(p) = v.t_player() else { return None };
            if !p.ready() {
                return if anim::clock() - v.test.as_ref().unwrap().t0 > 8.0 { pstats(v, "never ready"); close(v, c) } else { None };
            }
            pstats(v, "first picture shown");
            grab(v, c, "p1_first");
            mark_rate(v);
            Some(2.0)
        }
        2 => {
            pstats(v, "after 2 s");
            rate(v, "playing 1x");
            grab(v, c, "p2_playing");
            v.t_toggle_play(c);
            Some(0.4)
        }
        3 => {
            pstats(v, "paused 0.4 s");
            mark_rate(v);
            Some(0.5)
        }
        4 => {
            rate(v, "paused (should be 0)");
            v.t_seek(10.0);
            Some(0.5)
        }
        5 => {
            pstats(v, "jumped to 10 s while paused");
            grab(v, c, "p3_jumped");
            v.t_toggle_play(c);
            Some(0.3)
        }
        6 => {
            mark_rate(v);
            Some(1.5)
        }
        7 => {
            rate(v, "playing after the jump");
            pstats(v, "playing");
            v.t_speed(c, 2.0);
            Some(0.6)
        }
        8 => {
            mark_rate(v);
            Some(2.0)
        }
        9 => {
            rate(v, "at 2x");
            pstats(v, "2x");
            v.t_speed(c, 1.0);
            let d = v.t_player().map(|p| p.duration()).unwrap_or(0.0);
            v.t_seek((d - 1.5).max(0.0));
            Some(3.0)
        }
        10 => {
            pstats(v, "after the end");
            util::log(&format!("test play: ended {}", v.t_player().map(|p| p.ended()).unwrap_or(false)));
            close(v, c)
        }
        _ => close(v, c),
    }
}

static LOOPS: std::sync::Mutex<Vec<(f64, f64, f64, u64, u64)>> = std::sync::Mutex::new(Vec::new());

/// Silence and jumps in what the speakers were given (stereo f32 at 48 kHz): (gaps over 4 ms, worst gap ms, clicks).
pub fn sound_check(tap: &[f32]) -> (usize, f64, usize) {
    let n = tap.len() / 2;
    let blk = 96; // 2 ms
    let mut rms = Vec::new();
    for b in 0..n / blk {
        let mut s = 0.0f64;
        for i in 0..blk {
            let x = tap[(b * blk + i) * 2] as f64;
            s += x * x;
        }
        rms.push((s / blk as f64).sqrt());
    }
    let mut sorted = rms.clone();
    sorted.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let med = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
    let (mut gaps, mut worst, mut run) = (0, 0.0f64, 0usize);
    for (i, r) in rms.iter().enumerate() {
        if i < 50 {
            continue; // the fade-in
        }
        if *r < med * 0.25 {
            run += 1;
        } else {
            if run >= 2 {
                gaps += 1;
                worst = worst.max(run as f64 * 2.0);
            }
            run = 0;
        }
    }
    // clicks: a sample that leaves the smooth path (second difference) far more than the tone allows
    let mut clicks = 0;
    let mut d2max = Vec::new();
    for i in 2..n {
        let a = tap[(i - 2) * 2];
        let b = tap[(i - 1) * 2];
        let c = tap[i * 2];
        d2max.push((c - 2.0 * b + a).abs());
    }
    let mut s2 = d2max.clone();
    s2.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let p99 = s2.get(s2.len() * 99 / 100).copied().unwrap_or(0.0);
    for (i, d) in d2max.iter().enumerate() {
        if i > 4800 && *d > p99 * 6.0 + 0.01 {
            clicks += 1;
        }
    }
    (gaps, worst, clicks)
}

pub fn loop_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let samples = 160u32; // 8 s at 20 a second
    match step {
        1 => {
            let Some(p) = v.t_player() else { return None };
            if !p.ready() {
                return None;
            }
            v.t_repeat(c, true);
            LOOPS.lock().unwrap().clear();
            Some(0.3)
        }
        s if s >= 2 && s < 2 + samples => {
            if let Some(p) = v.t_player() {
                let h = p.heard().unwrap_or_default();
                let (pres, skip, ..) = p.stats();
                LOOPS.lock().unwrap().push((anim::clock(), p.position(), h.c, pres, skip));
            }
            Some(0.05)
        }
        s if s == 2 + samples => {
            let l = LOOPS.lock().unwrap().clone();
            let Some(p) = v.t_player() else { return close(v, c) };
            let d = p.duration();
            // the place must always move on; at each loop it wraps to the start
            let mut wraps = 0;
            let mut stalls = 0;
            for w in l.windows(2) {
                let (dt, dp) = (w[1].0 - w[0].0, w[1].1 - w[0].1);
                if dp < -d / 2.0 {
                    wraps += 1;
                } else if dp < dt * 0.5 {
                    stalls += 1;
                }
            }
            let first = l.first().copied().unwrap_or_default();
            let last = l.last().copied().unwrap_or_default();
            let pics = (last.3 - first.3) as f64 / (last.0 - first.0).max(0.01);
            util::log(&format!("test loop: {:.2} s clip, {} samples over {:.2} s: {} loops, {} stalls of the place, heard c went {:.3} -> {:.3} ({:.3} s per s), pictures {:.1}/s, skipped {}", d, l.len(), last.0 - first.0, wraps, stalls, first.2, last.2, (last.2 - first.2) / (last.0 - first.0).max(0.01), pics, last.4 - first.4));
            let tap = p.sound_state(|s| s.tap.clone()).flatten().unwrap_or_default();
            let (gaps, worst, clicks) = sound_check(&tap);
            util::log(&format!("test loop: sound {:.2} s made: silent gaps {} (longest {:.0} ms), clicks {}", tap.len() as f64 / 96000.0, gaps, worst, clicks));
            pstats(v, "loop end");
            close(v, c)
        }
        _ => close(v, c),
    }
}

static FMT_T: std::sync::Mutex<f64> = std::sync::Mutex::new(0.0);

/// Every file of the folder in turn: opens, plays ~1.2 s, logs what it is and how it played, grabs the window.
pub fn formats_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let n = v.t_files() as u32;
    let i = (step - 1) / 2;
    if i >= n {
        return close(v, c);
    }
    if (step - 1) % 2 == 0 {
        if step > 1 {
            v.t_step(c, 1);
        }
        *FMT_T.lock().unwrap() = anim::clock();
        return Some(1.4);
    }
    let name = v.t_cur_name();
    match v.t_player() {
        Some(p) => {
            let f = p.format();
            let (pres, skip, late, dec, open_ms, first_ms, _) = p.stats();
            let sounding = p.heard().map(|h| h.sounding).unwrap_or(false);
            let snd = p.sound_state(|s| format!("{} track(s), sounding {}, err {:?}", s.tracks, sounding, s.error)).unwrap_or("no sound".into());
            let what = match &f {
                Some(f) => format!("{:?} {}x{} crop {}x{} turn {} fps {:.2} {:.2} s colour {} hdr {}", f.sub, f.tex_w, f.tex_h, f.crop.right - f.crop.left, f.crop.bottom - f.crop.top, f.rotation, f.fps, f.duration, f.color.0, f.hdr),
                None if p.audio_only() => format!("song, {:.2} s", p.duration()),
                None => "no picture".into(),
            };
            util::log(&format!("test formats {name}: {what} | open {open_ms:.0} ms first {first_ms:.0} ms | presented {pres} skipped {skip} late {late} decoded {dec} | pos {:.2} playing {} | {snd} | error {:?}", p.position(), p.playing(), p.error()));
        }
        None => util::log(&format!("test formats {name}: no player")),
    }
    let safe: String = name.chars().map(|ch| if ch.is_alphanumeric() { ch } else { '_' }).collect();
    grab(v, c, &format!("f_{safe}"));
    Some(0.2)
}

static VS: std::sync::Mutex<(f64, Vec<f64>, Vec<f64>, u32)> = std::sync::Mutex::new((0.0, Vec::new(), Vec::new(), 0));

/// Switching through videos: slow (4/s) then fast (30/s); the poster must be on screen at once, the player follow,
/// and in the end exactly one player plays (nothing left playing out of sight).
pub fn vswitch_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let slow = 24u32;
    let fast = 60u32;
    match step {
        1 => {
            v.switch_ms.clear();
            Some(0.5)
        }
        s if s >= 2 && s < 2 + slow * 2 => {
            if (s - 2) % 2 == 0 {
                // check the previous file's player: how long until its first picture
                v.t_step(c, 1);
                VS.lock().unwrap().0 = anim::clock();
                Some(0.12)
            } else {
                let ready = v.t_player().map(|p| p.ready()).unwrap_or(false);
                let av = v.t_player().is_some();
                let t0 = VS.lock().unwrap().0;
                if av {
                    if ready {
                        VS.lock().unwrap().1.push((anim::clock() - t0) * 1000.0);
                    } else {
                        VS.lock().unwrap().3 += 1;
                    }
                }
                Some(0.13)
            }
        }
        s if s == 2 + slow * 2 => {
            let g = VS.lock().unwrap().clone();
            util::log(&format!("test vswitch: slow (4/s): posters shown after {} | player picture ready within 120 ms in {} of {} video/song switches", stats(&v.switch_ms), g.1.len(), g.1.len() as u32 + g.3));
            v.switch_ms.clear();
            Some(0.3)
        }
        s if s > 2 + slow * 2 && s <= 2 + slow * 2 + fast => {
            v.t_step(c, 1);
            Some(1.0 / 30.0)
        }
        s if s == 3 + slow * 2 + fast => Some(1.5),
        s if s == 4 + slow * 2 + fast => {
            util::log(&format!("test vswitch: fast (30/s): shown after {}", stats(&v.switch_ms)));
            util::log(&format!("test vswitch: after stopping on {}: players alive {}, playing {}, this one playing {} sounding {}", v.t_cur_name(), crate::player::live_count(), crate::player::playing_count(), v.t_player().map(|p| p.playing()).unwrap_or(false), v.t_player().and_then(|p| p.heard()).map(|h| h.sounding).unwrap_or(false)));
            pstats(v, "vswitch end");
            close(v, c)
        }
        _ => close(v, c),
    }
}

/// Stays open playing for `--seconds` (default 12) with the bars hidden (memory and processor are read from outside,
/// tests\usage2.ps1), then logs the player's numbers.
pub fn stay_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let secs = util::arg("--seconds").and_then(|s| s.parse::<f64>().ok()).unwrap_or(12.0);
    match step {
        1 => {
            v.t_bars(c.ui, false);
            Some(secs)
        }
        _ => {
            pstats(v, "stay end");
            let (cm, ws) = util::proc_mem();
            util::log(&format!("test stay: commit {cm:.1} MB, working set {ws:.1} MB"));
            close(v, c)
        }
    }
}

/// Hold for 2x and clicks on the picture, then scrubbing the time bar.
pub fn hold_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let p = || ();
    let _ = p;
    match step {
        1 => {
            let Some(p) = v.t_player() else { return None };
            if !p.ready() {
                return None;
            }
            Some(1.0)
        }
        2 => {
            // a hold: 2x after 0.3 s, back when let go
            v.t_press(c, true);
            mark_rate(v);
            Some(0.25)
        }
        3 => {
            util::log(&format!("test hold: 0.25 s into the press: speed {} playing {}", v.t_speed_now(), v.t_player().map(|p| p.playing()).unwrap_or(false)));
            Some(0.35)
        }
        4 => {
            mark_rate(v);
            Some(1.5)
        }
        5 => {
            rate(v, "held");
            util::log(&format!("test hold: held 2.1 s: speed {}", v.t_speed_now()));
            v.t_press(c, false);
            Some(0.5)
        }
        6 => {
            mark_rate(v);
            Some(1.0)
        }
        7 => {
            rate(v, "after letting go");
            util::log(&format!("test hold: let go: speed {} playing {}", v.t_speed_now(), v.t_player().map(|p| p.playing()).unwrap_or(false)));
            // a short click on a playing video pauses (when the button comes up)
            v.t_press(c, true);
            Some(0.1)
        }
        8 => {
            let during = v.t_player().map(|p| p.playing()).unwrap_or(false);
            v.t_press(c, false);
            util::log(&format!("test hold: short click: playing while pressed {during}"));
            Some(0.3)
        }
        9 => {
            util::log(&format!("test hold: after the click: playing {}", v.t_player().map(|p| p.playing()).unwrap_or(false)));
            // a press on a paused video plays at once
            v.t_press(c, true);
            Some(0.05)
        }
        10 => {
            util::log(&format!("test hold: pressed a paused video: playing {}", v.t_player().map(|p| p.playing()).unwrap_or(false)));
            v.t_press(c, false);
            Some(0.5)
        }
        // scrubbing: 20 moves a second for 1.5 s, then let go
        s if s >= 11 && s < 41 => {
            let k = (s - 11) as f32;
            v.t_scrub(c, Some(200.0 + k * 15.0));
            if s == 11 {
                mark_rate(v);
            }
            Some(0.05)
        }
        41 => {
            let h = v.t_player().and_then(|p| p.heard());
            util::log(&format!("test scrub: while dragging: sounding {} pos {:.3} (asked {:.3})", h.map(|h| h.sounding).unwrap_or(false), v.t_player().map(|p| p.position()).unwrap_or(0.0), (200.0 + 29.0 * 15.0) / 1000.0 * v.t_player().map(|p| p.duration()).unwrap_or(0.0)));
            v.t_scrub(c, None);
            Some(0.8)
        }
        42 => {
            pstats(v, "after scrubbing");
            close(v, c)
        }
        _ => close(v, c),
    }
}

/// Pictures of the player in every look (window grabs: the real composed window, video included).
pub fn vshots_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let looks = ["Halo", "Ink", "Neutral"];
    let per = 2u32;
    let k = step - 1;
    if k < looks.len() as u32 * per {
        let look = looks[(k / per) as usize];
        if k % per == 0 {
            v.t_set_look(c, look);
            return Some(1.2);
        }
        grab(v, c, &format!("vs_{}_bar", look.to_lowercase()));
        return Some(0.2);
    }
    let k = k - looks.len() as u32 * per;
    match k {
        0 => {
            v.t_set_look(c, "Halo");
            v.t_act(c, "rotate");
            Some(0.12)
        }
        1 => {
            grab(v, c, "vs_turning");
            Some(0.8)
        }
        2 => {
            grab(v, c, "vs_turned");
            v.t_act(c, "rotate");
            v.t_act(c, "rotate");
            v.t_act(c, "rotate");
            Some(0.9)
        }
        3 => {
            v.t_act(c, "zoomin");
            v.t_act(c, "zoomin");
            v.t_act(c, "zoomin");
            Some(0.8)
        }
        4 => {
            grab(v, c, "vs_zoomed");
            v.t_act(c, "fit");
            Some(0.6)
        }
        5 => {
            v.t_act(c, "videomore");
            Some(0.5)
        }
        6 => {
            grab(v, c, "vs_menu");
            c.ui.close_menu();
            v.t_act(c, "mini");
            Some(1.2)
        }
        7 => {
            grab(v, c, "vs_mini");
            v.t_act(c, "mini");
            Some(1.0)
        }
        8 => {
            grab(v, c, "vs_back");
            // the song
            for _ in 0..20 {
                if v.t_cur_name().ends_with(".mp3") {
                    break;
                }
                v.t_step(c, 1);
            }
            Some(1.5)
        }
        9 => {
            grab(v, c, "vs_song");
            close(v, c)
        }
        _ => close(v, c),
    }
}

static SPAM: std::sync::Mutex<(Vec<f64>, u32)> = std::sync::Mutex::new((Vec::new(), 0));

/// Play/pause clicked every 70-160 ms for 4 s at 200% volume: the shown picture never goes back or skips ahead, the
/// sound has no clicks and never passes full scale (the limiter).
pub fn spam_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    match step {
        1 => {
            let Some(p) = v.t_player() else { return None };
            if !p.ready() {
                return None;
            }
            v.t_volume(c, 2.0, false);
            SPAM.lock().unwrap().0.clear();
            Some(1.0)
        }
        s if s >= 2 && s < 2 + 34 => {
            v.t_toggle_play(c);
            if let Some(p) = v.t_player() {
                SPAM.lock().unwrap().0.push(p.position());
            }
            let w = [0.07, 0.16, 0.09, 0.13, 0.11, 0.15][(s % 6) as usize];
            Some(w)
        }
        36 => {
            // play on for a moment, then read what was made
            if !v.t_player().map(|p| p.playing()).unwrap_or(true) {
                v.t_toggle_play(c);
            }
            Some(1.5)
        }
        37 => {
            let pos = SPAM.lock().unwrap().0.clone();
            let back = pos.windows(2).filter(|w| w[1] < w[0] - 0.001).count();
            let Some(p) = v.t_player() else { return close(v, c) };
            let (pres, skip, late, ..) = p.stats();
            let tap = p.sound_state(|s| s.tap.clone()).flatten().unwrap_or_default();
            let peak = tap.iter().fold(0f32, |m, x| m.max(x.abs()));
            let (gaps, worst, clicks) = sound_check(&tap);
            util::log(&format!("test spam: 34 clicks: place went back {back} times, pictures presented {pres} skipped {skip} late {late}; sound {:.1} s at 200%: peak {peak:.3} (limiter ceiling 0.977), clicks {clicks}, silent stretches {gaps} (longest {worst:.0} ms: the pauses)", tap.len() as f64 / 96000.0));
            close(v, c)
        }
        _ => close(v, c),
    }
}

/// Several sound tracks: the sources found (file order, names), then "only" each one, then everything again.
pub fn tracks_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let base = crate::viewer::M_TRACK_BASE;
    let report = |v: &Viewer, what: &str| {
        let p = v.t_player();
        let n = p.and_then(|p| p.sound_state(|s| (s.tracks, s.level))).unwrap_or((0, 0.0));
        util::log(&format!("test tracks {what}: heard tracks {} level {:.3} sounding {}", n.0, n.1, p.and_then(|p| p.heard()).map(|h| h.sounding).unwrap_or(false)));
    };
    match step {
        1 => Some(2.0),
        2 => {
            util::log(&format!("test tracks: sources {:?}", v.t_sources()));
            report(v, "everything");
            v.t_menu_item(c, base + 1);
            Some(1.2)
        }
        3 => {
            report(v, "only source 1");
            v.t_menu_item(c, base + 2);
            Some(1.2)
        }
        4 => {
            report(v, "only source 2");
            v.t_menu_item(c, base);
            Some(1.2)
        }
        5 => {
            report(v, "everything again");
            pstats(v, "tracks end");
            close(v, c)
        }
        _ => close(v, c),
    }
}

/// The player's keys: Space, frame steps . and , (one picture each), J / L, Up / Down, M, R.
pub fn keys2_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let pos = |v: &Viewer| v.t_player().map(|p| p.position()).unwrap_or(-1.0);
    let key = |v: &mut Viewer, c: &mut Ctx, k: VIRTUAL_KEY, shift: bool| {
        let used = v.t_video_key(c, k.0, shift);
        let _ = used;
    };
    match step {
        1 => Some(1.0),
        2 => {
            key(v, c, VK_SPACE, false);
            Some(0.4)
        }
        3 => {
            util::log(&format!("test keys2: Space paused: playing {} at {:.4}", v.t_player().map(|p| p.playing()).unwrap_or(true), pos(v)));
            key(v, c, VK_OEM_PERIOD, false);
            Some(0.25)
        }
        4 => {
            util::log(&format!("test keys2: . -> {:.4}", pos(v)));
            key(v, c, VK_OEM_PERIOD, false);
            Some(0.25)
        }
        5 => {
            util::log(&format!("test keys2: . -> {:.4}", pos(v)));
            key(v, c, VK_OEM_COMMA, false);
            Some(0.25)
        }
        6 => {
            util::log(&format!("test keys2: , -> {:.4}", pos(v)));
            key(v, c, VIRTUAL_KEY(b'L' as u16), false);
            Some(0.3)
        }
        7 => {
            util::log(&format!("test keys2: L (skip forward) -> {:.4}", pos(v)));
            key(v, c, VIRTUAL_KEY(b'J' as u16), false);
            Some(0.3)
        }
        8 => {
            util::log(&format!("test keys2: J (skip back) -> {:.4}", pos(v)));
            key(v, c, VK_RIGHT, true);
            Some(0.3)
        }
        9 => {
            util::log(&format!("test keys2: Shift+Right -> {:.4}", pos(v)));
            let g0 = v.s.volume;
            key(v, c, VK_UP, false);
            key(v, c, VK_UP, false);
            let g1 = v.s.volume;
            key(v, c, VIRTUAL_KEY(b'M' as u16), false);
            util::log(&format!("test keys2: Up Up: volume {g0:.2} -> {g1:.2}; M: muted {}", v.s.muted));
            key(v, c, VIRTUAL_KEY(b'M' as u16), false);
            key(v, c, VIRTUAL_KEY(b'R' as u16), false);
            util::log(&format!("test keys2: R: repeat {}", v.s.repeat));
            close(v, c)
        }
        _ => close(v, c),
    }
}

pub fn stats_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    match step {
        1 => Some(0.8),
        2 => {
            let _ = v.t_video_key_ctrl(c, b'P' as u16);
            Some(2.3)
        }
        3 => {
            grab(v, c, "stats");
            let _ = VK_SPACE;
            close(v, c)
        }
        _ => close(v, c),
    }
}

/// The user's round (28 Nov): compact Halo bar frosted and clear, the speed slider, the volume number, the mini player.
pub fn glass_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    match step {
        1 => Some(1.5),
        2 => {
            grab(v, c, "g1_frosted");
            v.t_set_clear(c, true);
            Some(1.0)
        }
        3 => {
            grab(v, c, "g2_clear");
            v.t_act(c, "speed");
            Some(0.6)
        }
        4 => {
            grab(v, c, "g3_speed");
            v.t_act(c, "speed");
            v.t_volume(c, 1.2, false);
            Some(0.4)
        }
        5 => {
            grab(v, c, "g4_volume");
            v.t_act(c, "mini");
            Some(1.2)
        }
        6 => {
            grab(v, c, "g5_mini");
            v.t_act(c, "mini");
            close(v, c)
        }
        _ => close(v, c),
    }
}

/// Settings over a playing video: two grabs 0.6 s apart (is the video live behind it?), and the video's place moving.
pub fn setveil_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let tag = util::arg("--tag").unwrap_or_default();
    match step {
        1 => Some(1.0),
        2 => {
            v.t_act(c, "settings");
            Some(1.0)
        }
        3 => {
            mark_rate(v);
            grab(v, c, &format!("sv_{tag}_1"));
            Some(0.6)
        }
        4 => {
            grab(v, c, &format!("sv_{tag}_2"));
            rate(v, &format!("{tag}: behind Settings"));
            close(v, c)
        }
        _ => close(v, c),
    }
}

/// Every menu and popup over the video (Clear / Frosted glass): grabs mn_<tag>_<what>.png for the contrast check.
pub fn menus_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let tag = util::arg("--tag").unwrap_or_default();
    let g = |v: &Viewer, c: &mut Ctx, w: &str| grab(v, c, &format!("mn_{tag}_{w}"));
    match step {
        1 => Some(1.2),
        2 => {
            v.t_bars(c.ui, true);
            v.t_act(c, "more");
            Some(0.6)
        }
        3 => {
            g(v, c, "more");
            c.ui.close_menu();
            v.t_act(c, "videomore");
            Some(0.6)
        }
        4 => {
            g(v, c, "videomore");
            c.ui.close_menu();
            v.t_context(c);
            Some(0.6)
        }
        5 => {
            g(v, c, "context");
            c.ui.close_menu();
            v.t_bars(c.ui, true);
            v.t_speed(c, 1.25);
            v.t_act(c, "speed");
            Some(0.6)
        }
        6 => {
            g(v, c, "speed");
            v.t_act(c, "speed");
            v.t_volume(c, 0.85, false);
            Some(0.4)
        }
        7 => {
            g(v, c, "volume");
            c.ui.toast("Copied to the clipboard", '\u{E8C8}');
            Some(0.6)
        }
        8 => {
            g(v, c, "toast");
            v.t_act(c, "info");
            Some(0.7)
        }
        9 => {
            g(v, c, "info");
            v.t_act(c, "info");
            v.t_act(c, "settings");
            Some(1.0)
        }
        10 => {
            if let Some(d) = v.t_order_dropdown() {
                c.ui.activate(d);
            }
            Some(0.6)
        }
        11 => {
            g(v, c, "dropdown");
            close(v, c)
        }
        _ => close(v, c),
    }
}

/// Every speed in every look: the chip and the popup button never cut the number (run with --w for narrow windows).
pub fn speedfit_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    use crate::viewer::SPEEDS_T as SP;
    let looks = ["Halo", "Ink", "Neutral"];
    let per = SP.len() as u32 + 3;
    let i = step.saturating_sub(1);
    if step == 0 || i >= per * looks.len() as u32 {
        return close(v, c);
    }
    let (li, k) = ((i / per) as usize, i % per);
    match k {
        0 => {
            c.ui.close_menu();
            v.t_set_look(c, looks[li]);
            Some(0.6)
        }
        k if (k as usize) <= SP.len() => {
            if k > 1 {
                let s = v.t_speed_fit(c.ui);
                util::log(&format!("test speedfit {} {}: {s}", looks[li], c.ui.w));
            }
            v.t_bars(c.ui, true);
            v.t_speed(c, SP[k as usize - 1]);
            Some(0.15)
        }
        k if k as usize == SP.len() + 1 => {
            let s = v.t_speed_fit(c.ui);
            util::log(&format!("test speedfit {} {}: {s}", looks[li], c.ui.w));
            v.t_speed(c, 0.25);
            v.t_act(c, "speed");
            Some(0.5)
        }
        _ => {
            let s = v.t_speed_fit(c.ui);
            util::log(&format!("test speedfit {} {} popup: {s}", looks[li], c.ui.w));
            grab(v, c, &format!("spd_{}_{}", looks[li], c.ui.w as i32));
            v.t_act(c, "speed");
            Some(0.3)
        }
    }
}

/// The time bar and edge line keep up with a playing video while the bars rest (mouse away): --look, --mini, --tag.
pub fn tbar_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let tag = util::arg("--tag").unwrap_or_default();
    match step {
        1 => Some(1.0),
        2 => {
            if util::flag("--mini") {
                v.t_act(c, "mini");
            }
            Some(1.0)
        }
        3 => {
            v.t_bars(c.ui, util::flag("--shown"));
            Some(0.8)
        }
        4..=9 => {
            util::log(&format!("test tbar {tag} {}: {}", step - 3, v.t_tbar(c.ui)));
            grab(v, c, &format!("tb_{tag}_{}", step - 3));
            Some(0.5)
        }
        _ => close(v, c),
    }
}

/// A-B band: A at 4 s, B at 9 s, in every look and Halo's mini player; grabs ab_<look>.png and checks the loop.
pub fn abband_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_OEM_4, VK_OEM_6};
    let looks = ["Halo", "Ink", "Neutral", "HaloMini"];
    let i = step.saturating_sub(1);
    if step == 0 || i >= 6 * looks.len() as u32 {
        return close(v, c);
    }
    let (li, k) = ((i / 6) as usize, i % 6);
    let look = looks[li];
    match k {
        0 => {
            v.t_set_look(c, look.trim_end_matches("Mini"));
            if look.ends_with("Mini") {
                v.t_act(c, "mini");
            }
            Some(0.8)
        }
        1 => {
            v.t_seek(4.0);
            Some(0.3)
        }
        2 => {
            v.t_video_key(c, VK_OEM_4.0, false);
            v.t_seek(9.0);
            Some(0.3)
        }
        3 => {
            v.t_video_key(c, VK_OEM_6.0, false);
            v.t_bars(c.ui, true);
            Some(0.6)
        }
        4 => {
            grab(v, c, &format!("ab_{look}"));
            let pos = v.t_player().map(|p| p.position()).unwrap_or(-1.0);
            util::log(&format!("test abband {look}: position {pos:.2} (loop 4-9) band {:?}", c.ui.ab_band.as_ref().map(|b| (b.0.len(), b.1, b.2))));
            Some(0.1)
        }
        _ => {
            v.t_video_key(c, windows::Win32::UI::Input::KeyboardAndMouse::VK_OEM_5.0, false);
            if look.ends_with("Mini") {
                v.t_act(c, "mini");
            }
            Some(0.3)
        }
    }
}

/// The mini player's speaker (run with -Set "miniVolume=1"): grabs mv_<look>_{1,2,3}: plain, volume number, muted.
pub fn minivol_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let looks = ["Halo", "Ink", "Neutral"];
    let i = step.saturating_sub(1);
    if step == 0 || i >= 5 * looks.len() as u32 {
        return close(v, c);
    }
    let (li, k) = ((i / 5) as usize, i % 5);
    let look = looks[li];
    match k {
        0 => {
            v.t_set_look(c, look);
            v.t_act(c, "mini");
            Some(0.9)
        }
        1 => {
            v.t_bars(c.ui, true);
            grab(v, c, &format!("mv_{look}_1"));
            v.t_volume(c, 0.65, false);
            Some(0.3)
        }
        2 => {
            grab(v, c, &format!("mv_{look}_2"));
            v.t_video_key(c, 0x4D, false);
            Some(0.4)
        }
        3 => {
            grab(v, c, &format!("mv_{look}_3"));
            util::log(&format!("test minivol {look}: muted after M {}", v.t_muted()));
            v.t_video_key(c, 0x4D, false);
            Some(0.2)
        }
        _ => {
            v.t_act(c, "mini");
            Some(0.4)
        }
    }
}

/// A menu open over the bars while the video plays on (the time label redraws under it): grabs mo_<tag>_{0,1,2}.
pub fn menuover_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let tag = util::arg("--tag").unwrap_or_default();
    match step {
        1 => Some(1.0),
        2 => {
            v.t_bars(c.ui, true);
            v.t_act(c, "videomore");
            Some(0.5)
        }
        3..=5 => {
            grab(v, c, &format!("mo_{tag}_{}", step - 3));
            Some(1.2)
        }
        _ => close(v, c),
    }
}

/// Real-screen checks driven by the probe's scripted mouse (run with --real-pointer): logs the state every 0.2 s for
/// --secs seconds. --mini enters the mini player first and writes its speaker's screen centre to <out>\speaker.txt.
pub fn watch_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let secs: u32 = util::arg("--secs").and_then(|s| s.parse().ok()).unwrap_or(8);
    match step {
        1 => {
            if util::flag("--mini") {
                v.t_act(c, "mini");
            }
            Some(0.8)
        }
        2 => {
            if let Some((x, y)) = v.t_close_screen(c.ui) {
                let out = util::arg("--out").unwrap_or_else(|| ".".into());
                let _ = std::fs::write(format!("{out}\\close.txt"), format!("{x},{y}"));
            }
            if let Some((x, y)) = v.t_speaker_screen(c.ui) {
                let out = util::arg("--out").unwrap_or_else(|| ".".into());
                let _ = std::fs::write(format!("{out}\\speaker.txt"), format!("{x},{y}"));
                util::log(&format!("test watch: speaker at {x},{y}"));
            }
            Some(0.1)
        }
        s if s < 3 + secs * 5 => {
            util::log(&format!("test watch {:.1} s: {}", (s - 3) as f64 * 0.2, v.t_watch(c.ui)));
            if s == 2 + secs * 5 {
                let tag = util::arg("--tag").unwrap_or_default();
                grab(v, c, &format!("watch_{tag}_end"));
            }
            Some(0.2)
        }
        _ => close(v, c),
    }
}

/// Hold for 2x whose release never arrives (let go outside the window): the hold must end by itself.
pub fn holdlost_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    match step {
        1 => Some(1.0),
        2 => {
            v.t_press(c, true);
            Some(0.8)
        }
        3 => {
            util::log(&format!("test holdlost: held: speed {}", v.t_speed_now()));
            v.t_lose_release();
            Some(0.4)
        }
        4 => {
            util::log(&format!("test holdlost: button up, no release: speed {} ({})", v.t_speed_now(), v.t_watch(c.ui)));
            v.t_act(c, "mini");
            Some(0.6)
        }
        5 => {
            v.t_press(c, true);
            Some(0.8)
        }
        6 => {
            util::log(&format!("test holdlost: mini held: speed {}", v.t_speed_now()));
            v.t_lose_release();
            Some(0.4)
        }
        7 => {
            util::log(&format!("test holdlost: mini button up, no release: speed {}", v.t_speed_now()));
            close(v, c)
        }
        _ => close(v, c),
    }
}

/// Round 2 pictures per look: Settings scrolled (soft fade under the header), the speed wheel's number, the resume
/// card; then Ink's mini player. Grabs r2_<what>_<look>.png.
pub fn round2_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let looks = ["Halo", "Ink", "Neutral"];
    let per = 8u32;
    let i = step.saturating_sub(1);
    if step == 0 {
        return close(v, c);
    }
    if i >= per * looks.len() as u32 {
        return match i - per * looks.len() as u32 {
            0 => {
                v.t_set_look(c, "Ink");
                v.t_act(c, "mini");
                Some(0.9)
            }
            1 => {
                v.t_bars(c.ui, true);
                Some(0.5)
            }
            2 => {
                grab(v, c, "r2_inkmini");
                Some(0.1)
            }
            _ => close(v, c),
        };
    }
    let (look, k) = (looks[(i / per) as usize], i % per);
    match k {
        0 => {
            v.t_set_look(c, look);
            Some(0.6)
        }
        1 => {
            v.t_act(c, "settings");
            Some(0.8)
        }
        2 => {
            let (x, y) = (c.ui.w / 2.0, c.ui.h / 2.0);
            c.ui.wheel(x, y, -2.0);
            Some(0.8)
        }
        3 => {
            grab(v, c, &format!("r2_settings_{look}"));
            v.t_close_settings(c);
            v.t_bars(c.ui, true);
            Some(0.5)
        }
        4 => {
            v.t_speed_wheel(c, 1.0);
            v.t_speed_wheel(c, 1.0);
            Some(0.4)
        }
        5 => {
            grab(v, c, &format!("r2_speedwheel_{look}"));
            util::log(&format!("test round2 {look}: speed after two notches up {}", v.t_speed_now()));
            v.t_speed(c, 1.0);
            v.t_resume_card(c.ui, 79.0);
            Some(0.6)
        }
        6 => {
            grab(v, c, &format!("r2_resume_{look}"));
            Some(0.1)
        }
        _ => Some(0.1),
    }
}

/// Skip buttons in every look (run with --scale 1 / 1.5 / 2): grabs sk_<look>_<scale>.png and logs where they are.
pub fn skipshot_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let looks = ["Halo", "Ink", "Neutral"];
    let i = step.saturating_sub(1);
    if step == 0 || i >= 2 * looks.len() as u32 {
        return close(v, c);
    }
    let look = looks[(i / 2) as usize];
    let sc = util::arg("--scale").unwrap_or_else(|| "1".into());
    if i % 2 == 0 {
        v.t_set_look(c, look);
        v.t_bars(c.ui, true);
        Some(0.7)
    } else {
        grab(v, c, &format!("sk_{look}_{sc}"));
        if let Some((x, y, w, h)) = v.t_skip_px(c.ui) {
            util::log(&format!("test skipshot {look} {sc}: {x} {y} {w} {h}"));
        }
        Some(0.1)
    }
}

/// Memory tour (Task Manager's private working set): one video; switching through the folder; Settings over a video;
/// the mini player; then --minutes of mixed use (switch every 5 s, Settings and the mini player now and then).
pub fn memtour_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let m = |what: &str| util::log(&format!("test memtour {what}: {:.1} MB private working set (commit {:.1} MB)", util::private_ws_mb(), util::proc_mem().0));
    let minutes: u32 = util::arg("--minutes").and_then(|s| s.parse().ok()).unwrap_or(0);
    match step {
        1 => Some(4.0),
        2 => {
            m("one video, 4 s playing");
            if util::flag("--compact") {
                let g = util::compact_heaps();
                util::log(&format!("test memtour compact gave back {g:.1} MB"));
                m("after compacting");
            }
            Some(0.1)
        }
        3..=26 => {
            v.t_step(c, 1);
            Some(0.5)
        }
        27 => Some(2.0),
        28 => {
            m("after 24 switches (0.5 s apart), 2 s later");
            v.t_act(c, "settings");
            Some(2.0)
        }
        29 => {
            m("Settings over a video");
            v.t_close_settings(c);
            v.t_act(c, "mini");
            Some(2.0)
        }
        30 => {
            m("mini player");
            v.t_act(c, "mini");
            Some(2.0)
        }
        31 => {
            m("back in the window");
            Some(0.1)
        }
        s if s >= 32 && s < 32 + minutes * 12 => {
            // every 5 s: next file; every 30 s Settings open for a moment, every 60 s the mini player
            let k = s - 32;
            v.t_step(c, 1);
            if k % 6 == 3 {
                v.t_act(c, "settings");
            }
            if k % 6 == 4 {
                v.t_close_settings(c);
            }
            if k % 12 == 8 || k % 12 == 10 {
                v.t_act(c, "mini");
            }
            if k % 12 == 11 {
                m(&format!("{} min of use", (k + 1) / 12));
            }
            Some(5.0)
        }
        _ => {
            m("end");
            close(v, c)
        }
    }
}

/// One video playing, no switching: memory at 2, 4, 8, 15, 30 s (does the start-up burst settle?).
pub fn memsettle_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let _ = v;
    let fine: Vec<f64> = (1..=20).map(|k| k as f64 * 0.5).collect();
    let at: Vec<f64> = if util::flag("--fine") { fine } else { vec![2.0, 4.0, 8.0, 15.0, 30.0] };
    let i = step as usize;
    if i >= 1 && i <= at.len() {
        if util::flag("--trim-early") && i > 1 && at[i - 2] == 8.0 {
            unsafe {
                let _ = windows::Win32::System::Threading::SetProcessWorkingSetSize(windows::Win32::System::Threading::GetCurrentProcess(), usize::MAX, usize::MAX);
            }
            util::log("test memsettle: trimmed at 8 s");
        }
        if i > 1 {
            util::log(&format!("test memsettle {:.1} s: {:.1} MB (commit {:.1} MB, players {}, threads {})", at[i - 2], util::private_ws_mb(), util::proc_mem().0, crate::player::live_count(), util::all_thread_cycles().len()));
        }
        return Some(at[i - 1] - if i > 1 { at[i - 2] } else { 0.0 });
    }
    if i == at.len() + 1 {
        if util::flag("--trim-test") {
            let before = util::private_ws_mb();
            unsafe {
                let _ = windows::Win32::System::Threading::SetProcessWorkingSetSize(windows::Win32::System::Threading::GetCurrentProcess(), usize::MAX, usize::MAX);
            }
            let after = util::private_ws_mb();
            util::log(&format!("test memsettle trim: {before:.1} -> {after:.1} MB right after Windows' working-set trim"));
        }
        if util::flag("--mem-report") {
            util::log(&format!("test memsettle report: {}", util::mem_report()));
        }
        util::log(&format!("test memsettle {:.0} s: {:.1} MB (commit {:.1} MB, players {})", at[at.len() - 1], util::private_ws_mb(), util::proc_mem().0, crate::player::live_count()));
    }
    close(v, c)
}

/// Round 3: Settings open in every look: right-click and "..." must open nothing, the top bars show only the window's
/// name and buttons. Grabs r3_settings_<look>.png.
pub fn round3_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let looks = ["Halo", "Ink", "Neutral"];
    let i = step.saturating_sub(1);
    if step == 0 || i >= 4 * looks.len() as u32 {
        return close(v, c);
    }
    let look = looks[(i / 4) as usize];
    match i % 4 {
        0 => {
            v.t_set_look(c, look);
            v.t_bars(c.ui, true);
            v.t_act(c, "settings");
            Some(0.8)
        }
        1 => {
            v.t_context(c);
            let ctx = c.ui.open_menu.is_some();
            c.ui.close_menu();
            v.t_act(c, "more");
            let more = c.ui.open_menu.is_some();
            c.ui.close_menu();
            util::log(&format!("test round3 {look}: over Settings right-click menu {ctx}, \"...\" menu {more}"));
            Some(0.3)
        }
        2 => {
            grab(v, c, &format!("r3_settings_{look}"));
            v.t_close_settings(c);
            Some(0.4)
        }
        _ => {
            v.t_context(c);
            util::log(&format!("test round3 {look}: without Settings right-click menu {}", c.ui.open_menu.is_some()));
            c.ui.close_menu();
            Some(0.3)
        }
    }
}

/// Every look: the top "..." menu and the video's "..." menu (run at several --w/--h). Grabs ms_<what>_<look>_<w>.png
/// and logs whether each menu stays clear of the bar its button is in.
pub fn menusizes_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let looks = ["Halo", "Ink", "Neutral"];
    let i = step.saturating_sub(1);
    if step == 0 || i >= 5 * looks.len() as u32 {
        return close(v, c);
    }
    let look = looks[(i / 5) as usize];
    let w = c.ui.w as i32;
    let report = |v: &Viewer, c: &Ctx, what: &str| {
        if let Some(m) = c.ui.open_menu {
            let mr = c.ui.n(m).rect;
            let owner = if let Kind::Menu { owner, scroll, .. } = &c.ui.n(m).kind { Some((*owner, scroll.max)) } else { None };
            if let Some((o, smax)) = owner {
                let br = c.ui.n(o).parent.map(|p| c.ui.n(p).rect).unwrap_or(c.ui.n(o).rect);
                let clear = mr.y >= br.b() - 0.5 || mr.b() <= br.y + 0.5;
                util::log(&format!("test menusizes {look} {w} {what}: menu {:.0},{:.0} {:.0}x{:.0} bar {:.0}..{:.0} clear of its bar {clear} scrolls {}", mr.x, mr.y, mr.w, mr.h, br.y, br.b(), smax > 0.0));
            }
        } else {
            util::log(&format!("test menusizes {look} {w} {what}: no menu"));
        }
        let _ = v;
    };
    match i % 5 {
        0 => {
            v.t_set_look(c, look);
            v.t_bars(c.ui, true);
            Some(0.6)
        }
        1 => {
            v.t_act(c, "more");
            Some(0.5)
        }
        2 => {
            report(v, c, "top more");
            grab(v, c, &format!("ms_top_{look}_{w}"));
            c.ui.close_menu();
            v.t_bars(c.ui, true);
            v.t_act(c, "videomore");
            Some(0.5)
        }
        3 => {
            report(v, c, "video more");
            grab(v, c, &format!("ms_video_{look}_{w}"));
            c.ui.close_menu();
            Some(0.3)
        }
        _ => Some(0.1),
    }
}

static PEAK: std::sync::Mutex<f64> = std::sync::Mutex::new(0.0);
fn peak_sample() {
    let m = util::private_ws_mb();
    let mut p = PEAK.lock().unwrap();
    if m > *p {
        *p = m;
    }
}
fn peak_take() -> f64 {
    std::mem::replace(&mut *PEAK.lock().unwrap(), 0.0)
}

/// Load-ahead benchmark (photos or videos, any preload): 20 switches at 4/s, 40 at 30/s; how soon each file shows,
/// Task Manager's memory at its peak in each phase, and 10 s after the last switch (settled, after the idle trim).
pub fn preloadbench_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let (slow, fast) = (20u32, 40u32);
    peak_sample();
    let p = v.s.preload;
    match step {
        1 => {
            if images::pending() > 0 {
                return None;
            }
            Some(1.5)
        }
        2 => {
            v.switch_ms.clear();
            peak_take();
            Some(0.05)
        }
        s if s >= 3 && s < 3 + slow => {
            v.t_step(c, 1);
            Some(0.25)
        }
        s if s == 3 + slow => {
            let inst = v.switch_ms.iter().filter(|m| **m < 1.0).count();
            util::log(&format!("test preloadbench preload {p} slow: shown after {} | instant {inst}/{} | memory peak {:.1} MB", stats(&v.switch_ms), v.switch_ms.len(), peak_take()));
            v.switch_ms.clear();
            Some(0.5)
        }
        s if s > 3 + slow && s <= 3 + slow + fast => {
            v.t_step(c, 1);
            Some(1.0 / 30.0)
        }
        s if s == 4 + slow + fast => {
            if !ready(v) {
                return None;
            }
            let inst = v.switch_ms.iter().filter(|m| **m < 1.0).count();
            util::log(&format!("test preloadbench preload {p} fast: shown after {} | instant {inst}/{} | memory peak {:.1} MB", stats(&v.switch_ms), v.switch_ms.len(), peak_take()));
            Some(3.0)
        }
        s if s == 5 + slow + fast => {
            util::log(&format!("test preloadbench preload {p} after 3 s: {:.1} MB", util::private_ws_mb()));
            Some(17.0)
        }
        s if s == 6 + slow + fast => {
            util::log(&format!("test preloadbench preload {p} after 20 s: {:.1} MB", util::private_ws_mb()));
            close(v, c)
        }
        _ => close(v, c),
    }
}
