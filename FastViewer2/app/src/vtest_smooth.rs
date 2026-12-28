// `--test smooth` (phase 4c chat 2): "Make smoother" on a COPY of the engine's 4 s HDR10 test clip (tests\smooth.ps1
// puts m_hdr10.mp4 into a scratch folder; the new file goes to `--save-to`). Hidden and silent. Checks: the video
// menu has 1.x's row "Make smoother [2x] [4x]"; a real click on its 2x button starts the job (the menu closes);
// the card shows the step; the file is "<name>_60fps.mp4" at twice the rate with twice the pictures, the same length,
// normal colours (8-bit BT.709). Its pictures against the SDR picture the clip was made from are checked afterwards by
// tests\smoothcheck.py (ffmpeg, tests only). Control: `--no-hdr-step` reads the HDR as it is (pale): smoothcheck FAILS.
use crate::ui::{ItemKind, Kind};
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::sync::atomic::{AtomicU32, Ordering};

static BAD: AtomicU32 = AtomicU32::new(0);

fn chk(what: &str, ok: bool, detail: &str) {
    if !ok {
        BAD.fetch_add(1, Ordering::Relaxed);
    }
    util::log(&format!("test smooth: {what}: {}{}", if ok { "ok" } else { "FAILED" }, if detail.is_empty() { String::new() } else { format!(" {detail}") }));
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let save_to = std::path::PathBuf::from(util::arg("--save-to").unwrap_or_default());
    // (None: the same step again a moment later)
    match step {
        1 => {
            BAD.store(0, Ordering::Relaxed);
            if v.t_player().is_none() {
                return None;
            }
            Some(0.5)
        }
        2 => {
            let text = v.t_menu_text(c.ui, "video");
            chk("the video menu has Make smoother [2x] [4x]", text.contains("Make smoother [2x] [4x]"), &format!("({text})"));
            // a real click on the row's 2x button (End first: in a short window the menu scrolls, the row is last)
            v.t_video_menu(c);
            c.ui.layout();
            c.ui.key_down(windows::Win32::UI::Input::KeyboardAndMouse::VK_END.0, false, false);
            Some(0.6)
        }
        3 => {
            crate::vtest::shot(c, "smooth_menu");
            Some(0.5)
        }
        4 => {
            c.ui.layout();
            let Some(m) = c.ui.open_menu else {
                chk("the menu opens", false, "");
                return Some(0.5);
            };
            let r = c.ui.n(m).rect;
            let (pad, ih) = (c.ui.theme.menu_pad, c.ui.theme.item_h);
            let mut at = None;
            if let Kind::Menu { items, scroll, .. } = &c.ui.n(m).kind {
                let mut y = r.y + pad - scroll.offset.peek();
                for it in items {
                    let h = it.height(ih);
                    if let ItemKind::Pair(ch) = &it.kind {
                        let b = crate::ui::pair_rects(crate::util::Rect::new(r.x, y, r.w, h), pad, ch.len());
                        at = b.first().map(|b| (b.cx(), b.cy()));
                    }
                    y += h;
                }
            }
            match at {
                Some((x, y)) => {
                    c.ui.mouse_move(x, y);
                    c.ui.mouse_down(x, y);
                    c.ui.mouse_up(x, y);
                    util::log(&format!("test smooth: click at {x:.0},{y:.0} in menu {r:?}: events {:?}", c.ui.events));
                    v.t_events(c);
                }
                None => chk("the row is there", false, ""),
            }
            chk("the menu closes", c.ui.open_menu.is_none(), "");
            chk("a click on 2x starts the job", v.t_cap_running(), &format!("({:?})", v.t_cap_last()));
            Some(1.0)
        }
        5 => {
            if v.t_cap_running() {
                return None;
            }
            util::log(&format!("test smooth: job said {:?}", v.t_cap_last()));
            let out = save_to.join("m_hdr10_60fps.mp4");
            chk("saved as <name>_60fps.mp4", out.is_file(), &out.display().to_string());
            let i = fvengine::probe::probe(&out, false).ok();
            let s = fvengine::probe::probe(&v.t_cur_path(), false).ok();
            if let (Some(i), Some(s)) = (i, s) {
                let (iv, sv) = (i.video.clone().unwrap_or_default(), s.video.clone().unwrap_or_default());
                chk("twice the rate", (iv.fps - 2.0 * sv.fps).abs() < 0.05, &format!("({:.3} / {:.3})", iv.fps, sv.fps));
                chk("the same length", (i.seconds - s.seconds).abs() < 0.1, &format!("({:.3} / {:.3} s)", i.seconds, s.seconds));
                chk("the same size", (iv.width, iv.height) == (sv.width, sv.height), &format!("({}x{})", iv.width, iv.height));
                chk("normal colours (no HDR)", !iv.hdr, "");
            }
            util::log(&format!("test smooth: made {}", out.display()));
            let n = BAD.load(Ordering::Relaxed);
            util::log(&if n == 0 { "test smooth: all ok".to_string() } else { format!("test smooth: {n} FAILED") });
            util::log("test smooth end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
        _ => None,
    }
}
