// `--test grid` (phase 4a): the grid on a big folder (tests\big, make-big.sh). Hidden, silent. Logs how long opening
// takes, when the first screen of thumbnails is in, search / sort / sizes / names / keys, scrolling (frames a second,
// the longest gap between frames), memory before / open / after scrolling the whole folder / closed, and a pick.
// `--test strip`: the thumbnail strip while switching (switch times with it on).
use crate::anim;
use crate::thumbs;
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::sync::Mutex;

#[derive(Default)]
struct St {
    t: f64,
    mem0: f64,
    presents0: u64,
    scroll_t0: f64,
    /// Times of the frames seen while scrolling (ticks with a new present count).
    stamps: Vec<f64>,
    last_presents: u64,
    name0: String,
}
static ST: Mutex<Option<St>> = Mutex::new(None);

fn st<R>(f: impl FnOnce(&mut St) -> R) -> R {
    let mut g = ST.lock().unwrap();
    f(g.get_or_insert_with(St::default))
}

fn log(s: &str) {
    util::log(&format!("test grid: {s}"));
}

fn grab(v: &Viewer, n: &str) {
    let out = util::arg("--out").unwrap_or_else(|| ".".into());
    let tag = util::arg("--tag").unwrap_or_default();
    let p = format!("{out}\\{n}{tag}.png");
    let ok = util::grab_window(windows::Win32::Foundation::HWND(v.t_hwnd() as _), &p);
    if !ok {
        log(&format!("grab {p} failed"));
    }
}

fn key(v: &mut Viewer, c: &mut Ctx, vk: u16) {
    let _ = v.t_key(c, vk, false, false);
}

/// Called every frame while the test scrolls: notes when a new frame went out.
pub fn tick(c: &mut Ctx) {
    let p = c.gfx.stats.presents.load(std::sync::atomic::Ordering::Relaxed);
    st(|s| {
        if s.scroll_t0 > 0.0 && p != s.last_presents {
            s.last_presents = p;
            s.stamps.push(anim::clock());
        }
    });
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    let presents = |c: &Ctx| c.gfx.stats.presents.load(std::sync::atomic::Ordering::Relaxed);
    match step {
        1 => {
            st(|s| {
                s.mem0 = util::private_ws_mb();
                s.name0 = v.t_cur_name();
            });
            log(&format!("{} files in the folder; memory before {:.1} MB", v.t_files(), util::private_ws_mb()));
            if util::flag("--mem-report") {
                log(&format!("report before: {}", util::mem_report()));
            }
            let t0 = anim::clock();
            v.t_act(c, "grid");
            let ms = (anim::clock() - t0) * 1000.0;
            st(|s| s.t = t0);
            log(&format!("opening took {ms:.2} ms (page built, {} tiles laid out)", v.t_files()));
            Some(0.0)
        }
        2 => {
            // the first screen of thumbnails
            if thumbs::pending() > 0 {
                return None;
            }
            let ms = (anim::clock() - st(|s| s.t)) * 1000.0;
            let (held, made, mean) = thumbs::stats();
            log(&format!("first thumbnails all in after {ms:.0} ms ({made} made, {mean:.1} ms each, {held} held)"));
            log(&format!("state: {}", v.t_grid(c.ui)));
            log(&format!("count text: {:?}", v.t_grid_count(c.ui)));
            Some(0.5)
        }
        3 => {
            grab(v, "g1_open");
            log(&format!("memory with the grid open {:.1} MB", util::private_ws_mb()));
            v.t_grid_names(c, true);
            Some(0.5)
        }
        4 => {
            if thumbs::pending() > 0 {
                return None;
            }
            grab(v, "g2_names");
            v.t_grid_size(c, 0);
            Some(0.6)
        }
        5 => {
            if thumbs::pending() > 0 {
                return None;
            }
            log(&format!("small: {}", v.t_grid(c.ui)));
            grab(v, "g3_small");
            v.t_grid_size(c, 2);
            Some(0.6)
        }
        6 => {
            if thumbs::pending() > 0 {
                return None;
            }
            log(&format!("large: {}", v.t_grid(c.ui)));
            grab(v, "g4_large");
            v.t_grid_size(c, 1);
            v.t_grid_names(c, false);
            Some(0.5)
        }
        7 => {
            v.t_grid_search(c, "birthday");
            Some(0.4)
        }
        8 => {
            log(&format!("search birthday: {:?} | {}", v.t_grid_count(c.ui), v.t_grid(c.ui)));
            grab(v, "g5_search");
            v.t_grid_search(c, "clip 1");
            Some(0.3)
        }
        9 => {
            log(&format!("search \"clip 1\" (two words): {:?}", v.t_grid_count(c.ui)));
            v.t_grid_search(c, "zzzz nothing");
            Some(0.4)
        }
        10 => {
            log(&format!("search nothing: {:?} | {}", v.t_grid_count(c.ui), v.t_grid(c.ui)));
            grab(v, "g6_empty");
            v.t_grid_search(c, "");
            v.t_grid_sort(c, 1);
            Some(0.3)
        }
        11 => {
            log(&format!("sort name: {}", v.t_grid(c.ui)));
            v.t_grid_sort(c, 4);
            Some(0.3)
        }
        12 => {
            log(&format!("sort largest: {}", v.t_grid(c.ui)));
            st(|s| s.t = anim::clock());
            v.t_grid_sort(c, 6);
            Some(0.2)
        }
        13 => {
            // longest first: waits for the lengths
            if thumbs::lengths_waiting(v.t_hwnd()) > 0 || v.t_grid_count(c.ui).contains("getting") {
                return None;
            }
            let ms = (anim::clock() - st(|s| s.t)) * 1000.0;
            log(&format!("sort longest (lengths read in {ms:.0} ms): {:?} | {}", v.t_grid_count(c.ui), v.t_grid(c.ui)));
            Some(0.4)
        }
        14 => {
            if thumbs::pending() > 0 {
                return None;
            }
            grab(v, "g7_longest");
            v.t_grid_sort(c, 0);
            Some(0.4)
        }
        15 => {
            // scrolling: the whole folder in 4 s (far faster than a hand), frames counted
            if thumbs::pending() > 0 {
                return None;
            }
            let p = presents(c);
            st(|s| {
                s.presents0 = p;
                s.last_presents = p;
                s.scroll_t0 = anim::clock();
                s.stamps.clear();
            });
            v.t_grid_scroll(c, 0.0, 0.0);
            v.t_grid_scroll(c, 1e9, 4000.0);
            Some(4.1)
        }
        16 => {
            let (t0, p0, stamps) = st(|s| (s.scroll_t0, s.presents0, std::mem::take(&mut s.stamps)));
            st(|s| s.scroll_t0 = 0.0);
            let dt = anim::clock() - t0;
            let n = presents(c) - p0;
            let mut gaps: Vec<f64> = stamps.windows(2).map(|w| (w[1] - w[0]) * 1000.0).collect();
            gaps.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let q = |p: f64| gaps.get(((gaps.len().max(1) - 1) as f64 * p) as usize).copied().unwrap_or(0.0);
            let (held, made, mean) = thumbs::stats();
            log(&format!("scrolled the whole folder in {dt:.1} s: {n} frames = {:.0} a second; between frames median {:.1} ms, 99% {:.1} ms, longest {:.1} ms; thumbnails made so far {made} ({mean:.1} ms each), held {held}", n as f64 / dt, q(0.5), q(0.99), q(1.0)));
            log(&format!("at the end: {}", v.t_grid(c.ui)));
            Some(0.3)
        }
        17 => {
            if thumbs::pending() > 0 {
                return None;
            }
            grab(v, "g8_end");
            log(&format!("memory after scrolling through everything {:.1} MB (held thumbnails {})", util::private_ws_mb(), thumbs::stats().0));
            // a hand's pace: a notch every 60 ms for 3 s
            let p = presents(c);
            st(|s| {
                s.presents0 = p;
                s.last_presents = p;
                s.scroll_t0 = anim::clock();
                s.stamps.clear();
                s.t = 0.0;
            });
            Some(0.0)
        }
        18..=67 => {
            let mode = util::arg("--wheel-mode").and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
            if mode == 1 {
                v.t_grid_scroll_by(c, -150.0 * (step - 17) as f32, 250.0);
            } else if mode == 2 {
                v.t_grid_scroll_by(c, -150.0 * (step - 17) as f32, 0.0);
            } else if mode == 3 {
            } else if mode == 4 {
                if let Some(n) = v.t_grid_node() {
                    c.ui.touch(n);
                }
            } else if let Some(n) = v.t_grid_node() {
                let r = c.ui.n(n).rect;
                c.ui.wheel(r.cx(), r.cy(), 1.0);
            }
            if step % 10 == 0 {
                log(&format!("memory at notch {}: {:.1} MB, thumbnails made {}, text layouts made {}, own allocations {:.1} MB, nodes {}", step - 17, util::private_ws_mb(), thumbs::stats().1, c.ui.text.made, util::ours_mb(), c.ui.nodes.len()));
            }
            Some(0.06)
        }
        68 => {
            let (t0, p0, stamps) = st(|s| (s.scroll_t0, s.presents0, std::mem::take(&mut s.stamps)));
            st(|s| s.scroll_t0 = 0.0);
            let dt = anim::clock() - t0;
            let n = presents(c) - p0;
            let mut gaps: Vec<f64> = stamps.windows(2).map(|w| (w[1] - w[0]) * 1000.0).collect();
            gaps.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let q = |p: f64| gaps.get(((gaps.len().max(1) - 1) as f64 * p) as usize).copied().unwrap_or(0.0);
            log(&format!("wheel, 50 notches in {dt:.1} s: {n} frames = {:.0} a second; between frames median {:.1} ms, 99% {:.1} ms, longest {:.1} ms", n as f64 / dt, q(0.5), q(0.99), q(1.0)));
            log(&format!("memory after the wheel test {:.1} MB", util::private_ws_mb()));
            Some(0.5)
        }
        69 => {
            log(&format!("memory just before Esc {:.1} MB", util::private_ws_mb()));
            key(v, c, VK_ESCAPE.0);
            log(&format!("memory just after Esc {:.1} MB", util::private_ws_mb()));
            log(&format!("Esc: grid {}, file {:?}; held thumbnails after closing {}", v.t_grid(c.ui), v.t_cur_name(), thumbs::stats().0));
            std::thread::spawn(|| {
                let t0 = std::time::Instant::now();
                if util::flag("--mem-report") {
                    std::thread::sleep(std::time::Duration::from_millis(400));
                    log(&format!("report 0.4 s after closing: {}", util::mem_report()));
                }
                for at in [0.05, 0.3, 0.7, 1.0, 2.0, 3.0, 5.0, 7.5, 9.0] {
                    let d = at - t0.elapsed().as_secs_f64();
                    if d > 0.0 {
                        std::thread::sleep(std::time::Duration::from_secs_f64(d));
                    }
                    log(&format!("memory {at} s after closing: {:.1} MB", util::private_ws_mb()));
                }
            });
            Some(9.5)
        }
        70 => {
            log(&format!("memory 9.5 s after closing {:.1} MB (before the grid {:.1} MB)", util::private_ws_mb(), st(|s| s.mem0)));
            key(v, c, b'G' as u16);
            Some(0.6)
        }
        71 => {
            log(&format!("G opens it again: {}", v.t_grid(c.ui)));
            // keys: Home, Right x3, Down x2, End, Up, then Enter opens that file
            key(v, c, VK_HOME.0);
            for _ in 0..3 {
                key(v, c, VK_RIGHT.0);
            }
            key(v, c, VK_DOWN.0);
            key(v, c, VK_DOWN.0);
            log(&format!("keys Home, Right x3, Down x2: {}", v.t_grid(c.ui)));
            key(v, c, VK_END.0);
            key(v, c, VK_UP.0);
            log(&format!("keys End, Up: {}", v.t_grid(c.ui)));
            key(v, c, VK_HOME.0);
            for _ in 0..5 {
                key(v, c, VK_RIGHT.0);
            }
            Some(0.4)
        }
        72 => {
            if thumbs::pending() > 0 {
                return None;
            }
            grab(v, "g9_keys");
            key(v, c, VK_RETURN.0);
            Some(0.6)
        }
        _ => {
            log(&format!("Enter on the 6th file: grid {}, file on screen now {:?} (was {:?})", v.t_grid(c.ui), v.t_cur_name(), st(|s| s.name0.clone())));
            util::log("test grid end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}

/// `--test strip`: the strip on, 40 slow and 60 fast switches (times as in `--test switch`), thumbnails after.
pub fn strip_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let slog = |s: &str| util::log(&format!("test strip: {s}"));
    let (slow, fast) = (40u32, 60u32);
    match step {
        1 => {
            if crate::images::pending() > 0 {
                return None;
            }
            slog(&format!("strip setting {}: {}", v.s.strip, v.t_strip(c.ui)));
            Some(0.6)
        }
        2 => {
            if thumbs::pending() > 0 {
                return None;
            }
            slog(&format!("at rest: {}", v.t_strip(c.ui)));
            grab(v, "s1_strip");
            v.switch_ms.clear();
            Some(0.05)
        }
        s if s >= 3 && s < 3 + slow => {
            v.t_step(c, 1);
            Some(0.25)
        }
        s if s == 3 + slow => {
            let inst = v.switch_ms.iter().filter(|m| **m < 1.0).count();
            slog(&format!("slow: {inst} of {} switches instant; {}", v.switch_ms.len(), v.t_strip(c.ui)));
            v.switch_ms.clear();
            Some(0.5)
        }
        s if s > 3 + slow && s <= 3 + slow + fast => {
            v.t_step(c, 1);
            Some(1.0 / 60.0)
        }
        s if s == 4 + slow + fast => {
            if crate::images::pending() > 0 {
                return None;
            }
            let mut m = v.switch_ms.clone();
            m.sort_by(|a, b| a.partial_cmp(b).unwrap());
            let q = |p: f64| m.get(((m.len().max(1) - 1) as f64 * p) as usize).copied().unwrap_or(0.0);
            slog(&format!("fast (60 a second): {} shown, median {:.2} ms, p90 {:.2} ms, max {:.2} ms; thumbnails asked during the run: {}", m.len(), q(0.5), q(0.9), q(1.0), v.t_strip(c.ui)));
            Some(0.8)
        }
        s if s == 5 + slow + fast => {
            if thumbs::pending() > 0 {
                return None;
            }
            slog(&format!("0.8 s after the last switch: {}", v.t_strip(c.ui)));
            grab(v, "s2_strip_after");
            Some(0.1)
        }
        _ => {
            util::log("test strip end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}
