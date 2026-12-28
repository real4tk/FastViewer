// Phase 4d tests (hidden, silent).
// `--test moretext`: every Settings page shows explanations of at most one short line (FOLD_AT characters) with a
// "More" link for the rest; "More" opens the whole text in place, "Less" folds it again; searching shows the whole
// text. Grabs `more_<page>.png` (top and bottom of the Videos page, closed and open).
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::sync::atomic::{AtomicU32, Ordering};

static BAD: AtomicU32 = AtomicU32::new(0);
const LONGEST: usize = 110;

fn chk(test: &str, what: &str, ok: bool, detail: &str) {
    if !ok {
        BAD.fetch_add(1, Ordering::Relaxed);
    }
    util::log(&format!("test {test}: {what}: {}{}", if ok { "ok" } else { "FAILED" }, if detail.is_empty() { String::new() } else { format!(" {detail}") }));
}

pub(crate) fn grab(v: &Viewer, n: &str) {
    let out = util::arg("--out").unwrap_or_else(|| ".".into());
    let p = format!("{out}\\{n}.png");
    let ok = util::grab_window(windows::Win32::Foundation::HWND(v.t_hwnd() as _), &p);
    util::log(&format!("test: grab {p} {ok}"));
}

fn wheel(c: &mut Ctx, n: f32) {
    let r = c.ui.n(c.ui.root).rect;
    c.ui.wheel(r.cx(), r.cy() + 60.0, n);
}

pub fn moretext(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    const T: &str = "moretext";
    let pages = v.t_settings_pages();
    let videos = pages.iter().position(|p| *p == "Videos and songs").unwrap_or(4);
    let n = pages.len() as u32;
    match step {
        1 => {
            BAD.store(0, Ordering::Relaxed);
            v.t_act(c, "settings");
            Some(0.8)
        }
        // every page: no long explanation left open
        s if s >= 2 && s < 2 + n => {
            let k = (s - 2) as usize;
            v.t_settings_go(c, k);
            c.ui.layout();
            let (texts, links) = v.t_texts(c.ui);
            let long: Vec<&String> = texts.iter().filter(|t| t.lines().next().map(|l| l.chars().count()).unwrap_or(0) > LONGEST).collect();
            chk(T, &format!("{}: no explanation over {LONGEST} characters", pages[k]), long.is_empty(), &format!("{} links; long: {:?}", links.len(), long.iter().map(|t| t.chars().take(50).collect::<String>()).collect::<Vec<_>>()));
            Some(0.3)
        }
        s if s == 2 + n => {
            v.t_settings_go(c, videos);
            Some(0.6)
        }
        s if s == 3 + n => {
            wheel(c, -40.0);
            Some(0.8)
        }
        s if s == 4 + n => {
            grab(v, "more_videos_closed");
            let (_, links) = v.t_texts(c.ui);
            let subs = links.iter().find(|l| l.2.contains("Show subtitles"));
            chk(T, "Show subtitles has a More link", subs.map(|l| l.1.ends_with("\u{1F}More")).unwrap_or(false), &format!("{:?}", links.iter().map(|l| l.2.clone()).collect::<Vec<_>>()));
            if let Some(l) = subs {
                let id = l.0;
                v.t_set_click(c, id);
            }
            Some(0.6)
        }
        s if s == 5 + n => {
            grab(v, "more_videos_open");
            let (texts, links) = v.t_texts(c.ui);
            let full = links.iter().any(|l| l.1.starts_with("Shows a .srt or .vtt file"));
            let less = links.iter().find(|l| l.2.contains("Show subtitles")).map(|l| l.1.clone()).unwrap_or_default();
            chk(T, "More opens the whole text, the link says Less", full && less.ends_with("\u{1F}Less"), &format!("full {full}, link {less:?}"));
            if let Some(l) = links.iter().find(|l| l.2.contains("Show subtitles")) {
                let id = l.0;
                v.t_set_click(c, id);
            }
            Some(0.6)
        }
        s if s == 6 + n => {
            let (texts, links) = v.t_texts(c.ui);
            let full = links.iter().any(|l| l.1.starts_with("Shows a .srt or .vtt file"));
            let more = links.iter().find(|l| l.2.contains("Show subtitles")).map(|l| l.1.clone()).unwrap_or_default();
            chk(T, "Less folds it again", !full && more.ends_with("\u{1F}More"), &format!("full {full}, link {more:?}"));
            v.t_search(c, "parakeet");
            Some(0.6)
        }
        s if s == 7 + n => {
            grab(v, "more_search");
            let (texts, links) = v.t_texts(c.ui);
            let full = texts.iter().any(|t| t.starts_with("Uses Parakeet by NVIDIA"));
            chk(T, "searching shows the whole text", full && links.is_empty(), &format!("full {full}, {} links", links.len()));
            let bad = BAD.load(Ordering::Relaxed);
            util::log(&format!("test {T}: {bad} things wrong"));
            util::log(&format!("test {T} end"));
            c.acts.push(Act::Close);
            Some(10.0)
        }
        _ => None,
    }
}

/// `--test accents` (-File a video, -Extra "--addons <empty folder>"): grabs of every place the look's accent fills
/// something (the video menu's Make smoother row, Settings' Download buttons, switches, the Done button), to check
/// them in a look whose accent is black.
pub fn accents(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    if step == 1 {
        if v.t_player().is_none() {
            return None;
        }
        // a look with a black accent (Halo with a black accent)
        v.t_set_look(c, "Custom");
        return Some(0.8);
    }
    let step = step - 1;
    match step {
        1 => {
            v.t_video_menu(c);
            c.ui.layout();
            c.ui.key_down(windows::Win32::UI::Input::KeyboardAndMouse::VK_END.0, false, false);
            Some(0.6)
        }
        2 => {
            // the pointer over the smoother row's last button (4x): it lights up, 2x stays quiet
            use crate::ui::{ItemKind, Kind};
            c.ui.layout();
            if let Some(m) = c.ui.open_menu {
                let r = c.ui.n(m).rect;
                let (pad, ih) = (c.ui.theme.menu_pad, c.ui.theme.item_h);
                let mut at = None;
                if let Kind::Menu { items, scroll, .. } = &c.ui.n(m).kind {
                    let mut y = r.y + pad - scroll.offset.peek();
                    for it in items {
                        let h = it.height(ih);
                        if let ItemKind::Pair(ch) = &it.kind {
                            let b = crate::ui::pair_rects(crate::util::Rect::new(r.x, y, r.w, h), pad, ch.len());
                            at = b.last().map(|b| (b.cx(), b.cy()));
                        }
                        y += h;
                    }
                }
                if let Some((x, y)) = at {
                    c.ui.mouse_move(x, y);
                }
            }
            Some(0.5)
        }
        3 => {
            // the pointer over the menu's last row's right end (the 4x button when the smoother row is there)
            grab(v, "acc_menu");
            let t = &c.ui.theme;
            util::log(&format!("test accents: accent {:?} on_accent {:?} accent_edge {:?} accent_fg {:?} window {:?} dark {}", t.accent, t.on_accent, t.accent_edge, t.accent_fg, t.window, t.dark));
            c.ui.close_menu();
            v.t_act(c, "settings");
            Some(0.8)
        }
        4 => {
            let pages = v.t_settings_pages();
            let k = pages.iter().position(|p| *p == "Videos and songs").unwrap_or(4);
            v.t_settings_go(c, k);
            Some(0.5)
        }
        5 => {
            wheel(c, -40.0);
            Some(0.8)
        }
        6 => {
            grab(v, "acc_videos_bottom");
            let pages = v.t_settings_pages();
            let k = pages.iter().position(|p| *p == "Viewing").unwrap_or(3);
            v.t_settings_go(c, k);
            Some(0.6)
        }
        7 => {
            grab(v, "acc_viewing");
            let pages = v.t_settings_pages();
            let k = pages.iter().position(|p| *p == "About").unwrap_or(8);
            v.t_settings_go(c, k);
            Some(0.6)
        }
        8 => {
            grab(v, "acc_about");
            util::log("test accents end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
        _ => None,
    }
}

// `--test update` (a scratch copy of the exe, `--update-port <port>` = tests\update\server.py's GitHub stand-in):
// the automatic check finds the newer test release, "Update now" downloads, checks and installs it, the new copy
// starts (`--test updated`, hidden) and says it is up, this one closes. `--test updated` logs what it is and closes.
pub fn update(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    const T: &str = "update";
    static T0: std::sync::Mutex<Option<std::time::Instant>> = std::sync::Mutex::new(None);
    let st = v.t_update_state();
    match step {
        1 => {
            *T0.lock().unwrap() = Some(std::time::Instant::now());
            util::log(&format!("test update: running {}, state {st}", crate::system::VERSION));
            Some(0.2)
        }
        // the start-up check (due: the scratch settings have no lastUpdateCheck)
        2 => {
            if st.starts_with("offer") {
                chk(T, "the start-up check offers the newer version", true, &st);
                return Some(0.8);
            }
            if st.starts_with("failed") || st.starts_with("latest") || T0.lock().unwrap().map(|t| t.elapsed().as_secs() > 20).unwrap_or(true) {
                chk(T, "the start-up check offers the newer version", false, &st);
                return Some(0.1);
            }
            None
        }
        3 => {
            grab(v, "update_offer");
            v.update_now(c);
            Some(0.2)
        }
        // downloading, checking, installing, starting: this process is closed by the update once the new one is up
        _ => {
            if st.starts_with("error") || T0.lock().unwrap().map(|t| t.elapsed().as_secs() > 60).unwrap_or(true) {
                chk(T, "the new version starts and takes over", false, &st);
                c.acts.push(Act::Close);
                return Some(30.0);
            }
            if step % 10 == 0 {
                util::log(&format!("test update: {st}"));
            }
            Some(0.1)
        }
    }
}

pub fn updated(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    match step {
        1 => {
            util::log(&format!("test updated: running {} from {}, started by an update: {}", crate::system::VERSION, crate::system::exe().display(), crate::system::arrived()));
            Some(4.0)
        }
        _ => {
            let _ = v;
            util::log("test updated end");
            c.acts.push(Act::Close);
            Some(30.0)
        }
    }
}

// `--test syspages`: Settings > Default app, Updates and About (pictures; the Default app page reads the test's made-up
// types only), then Check now without a stand-in (refused: tests never reach GitHub).
pub fn syspages(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let pages = v.t_settings_pages();
    let at = |n: &str| pages.iter().position(|p| *p == n).unwrap_or(0);
    match step {
        1 => {
            v.t_set_look(c, "Custom");
            Some(0.8)
        }
        2 => {
            v.t_act(c, "settings");
            Some(0.8)
        }
        3 => {
            v.t_settings_go(c, at("Default app"));
            Some(1.5)
        }
        4 => {
            grab(v, "sys_defaultapp");
            v.t_settings_go(c, at("Updates"));
            Some(0.8)
        }
        5 => {
            grab(v, "sys_updates");
            v.t_settings_go(c, at("About"));
            Some(0.8)
        }
        6 => {
            wheel(c, -40.0);
            Some(0.8)
        }
        7 => {
            grab(v, "sys_about");
            let (texts, links) = v.t_texts(c.ui);
            util::log(&format!("test syspages: about texts {:?} links {}", texts.iter().map(|t| t.chars().take(60).collect::<String>()).collect::<Vec<_>>(), links.len()));
            util::log(&format!("test syspages: update state {}", v.t_update_state()));
            Some(0.3)
        }
        _ => {
            util::log("test syspages end");
            c.acts.push(Act::Close);
            Some(30.0)
        }
    }
}
