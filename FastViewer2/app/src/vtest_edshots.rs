// `--test edshots` (round 5, 6 Dec 2026), hidden: a picture of every part of the editor the user sees, for the
// before / after review (round 5 asked for every button, menu and message of the editor to be gone through, and
// the list of changes shown with before/after pictures). Run on a 3-track clip with `--save-to <dir>`.
// Pictures (`--out`): e01_trim_open, e02_trim_cut, e03_menu_more, e04_menu_gif, e05_menu_discord (or the More menu
// when Discord lives there), e06_sound, e07_replace_ask, e08_speed_save, e09_card_running, e10_card_done,
// e11_crop_open, e12_crop_changed, e13_crop_shape, e14_video_menu. Each picture is taken one step before anything
// else changes (a picture is drawn at the next paint). The labels it finds are logged too.
use crate::ui::Kind;
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::cell::RefCell;

#[derive(Default)]
struct St {
    ph: u32,
    shot: bool,
}
thread_local! {
    static S: RefCell<St> = RefCell::new(St::default());
}
fn log(s: &str) {
    util::log(&format!("test edshots: {s}"));
}
fn next() {
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.ph += 1;
        s.shot = false;
    });
}
/// true = the picture was just asked for (come back next step); false = it was taken.
fn shoot(c: &mut Ctx, n: &str) -> bool {
    if S.with(|s| s.borrow().shot) {
        return false;
    }
    S.with(|s| s.borrow_mut().shot = true);
    crate::vtest::shot(c, n);
    true
}
/// The trim bar's buttons as shown: name[label] (hidden ones left out).
fn trim_row(v: &Viewer, c: &Ctx) -> String {
    let Some(ids) = v.t_trim_ids() else { return "no trim bar".into() };
    ids.iter()
        .filter(|(n, _)| !["strip", "bar", "ha", "hb"].contains(&n.as_str()))
        .filter(|(_, id)| c.ui.alive(*id) && c.ui.n(*id).shown)
        .map(|(n, id)| match &c.ui.n(*id).kind {
            Kind::Button { label, icon, .. } => format!("{n}[{label}{}]", if icon.is_some() { " +icon" } else { "" }),
            _ => n.clone(),
        })
        .collect::<Vec<_>>()
        .join(" ")
}
fn menu_text(v: &Viewer, c: &Ctx) -> String {
    v.t_open_menu_text(c.ui)
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    if step == 1 {
        log("start");
        return Some(1.0);
    }
    let ph = S.with(|s| s.borrow().ph);
    let d = v.t_video_ready().unwrap_or(0.0);
    match ph {
        0 => {
            if d <= 0.0 {
                return Some(0.2);
            }
            if v.t_trim().is_none() {
                v.t_do(c, "trim");
                return Some(1.5);
            }
            if shoot(c, "e01_trim_open") {
                return Some(0.4);
            }
            log(&format!("trim bar, nothing changed: {}", trim_row(v, c)));
            v.t_trim_set(c, d * 0.2, d * 0.7);
            next();
            Some(1.0)
        }
        1 => {
            if shoot(c, "e02_trim_cut") {
                return Some(0.4);
            }
            log(&format!("trim bar, a part chosen: {}", trim_row(v, c)));
            v.t_trim_click(c, "more");
            next();
            Some(0.6)
        }
        2 => {
            if shoot(c, "e03_menu_more") {
                return Some(0.4);
            }
            log(&format!("the More menu: {}", menu_text(v, c)));
            c.ui.close_menu();
            if !v.t_trim_click(c, "gif") || !v.t_trim_ids().map(|ids| ids.iter().any(|(n, id)| n == "gif" && c.ui.n(*id).shown)).unwrap_or(false) {
                log("no GIF button shown");
            }
            next();
            Some(0.6)
        }
        3 => {
            if c.ui.open_menu.is_some() {
                if shoot(c, "e04_menu_gif") {
                    return Some(0.4);
                }
                log(&format!("the GIF menu: {}", menu_text(v, c)));
                c.ui.close_menu();
            } else {
                log("the GIF button opens no menu");
            }
            let shown = v.t_trim_ids().map(|ids| ids.iter().any(|(n, id)| n == "discord" && c.ui.alive(*id) && c.ui.n(*id).shown)).unwrap_or(false);
            if shown {
                v.t_trim_click(c, "discord");
            } else {
                log("no Discord button: its sizes are in the More menu");
                v.t_trim_click(c, "more");
            }
            next();
            Some(0.6)
        }
        4 => {
            // (round 5: Discord is the More menu's "Send to Discord" side menu: open it for the picture)
            if c.ui.sub_menu.is_none() {
                if let Some(m) = c.ui.open_menu {
                    let at = match &c.ui.n(m).kind {
                        Kind::Menu { items, .. } => items.iter().position(|i| i.label == "Send to Discord"),
                        _ => None,
                    };
                    if let Some(i) = at {
                        c.ui.open_sub(i, false);
                        return Some(0.4);
                    }
                }
            }
            if shoot(c, "e05_menu_discord") {
                return Some(0.4);
            }
            log(&format!("the Discord sizes: {}", menu_text(v, c)));
            c.ui.close_sub();
            c.ui.close_menu();
            v.t_trim_click(c, "sound");
            next();
            Some(0.6)
        }
        5 => {
            if shoot(c, "e06_sound") {
                return Some(0.4);
            }
            log(&format!("the Sound panel: {:?} rows", v.t_trim_sound_rows()));
            v.t_trim_click(c, "sound");
            v.t_trim_click(c, "replace");
            next();
            Some(0.6)
        }
        6 => {
            if shoot(c, "e07_replace_ask") {
                return Some(0.4);
            }
            log(&format!("the Replace question: {}", v.t_dialog_text(c.ui)));
            v.t_trim_replace_answer(c, 1);
            v.t_speed(c, 1.5);
            v.t_trim_click(c, "save");
            next();
            Some(0.6)
        }
        7 => {
            if shoot(c, "e08_speed_save") {
                return Some(0.4);
            }
            log(&format!("Save clip at 1.5x: {}", menu_text(v, c)));
            c.ui.close_menu();
            v.t_speed(c, 1.0);
            v.t_trim_click(c, "save");
            next();
            Some(0.05)
        }
        8 => {
            if shoot(c, "e09_card_running") {
                return Some(0.05);
            }
            log(&format!("the card while saving: {}", v.t_card_text(c)));
            next();
            Some(0.3)
        }
        9 => {
            if v.t_job().0 {
                return Some(0.2);
            }
            if shoot(c, "e10_card_done") {
                return Some(0.4);
            }
            log(&format!("the card when done: {} | buttons: {}", v.t_card_text(c), v.t_card_buttons(c.ui)));
            if v.t_trim().is_some() {
                v.t_do(c, "trim");
            }
            next();
            Some(0.8)
        }
        10 => {
            if v.t_crop().is_none() {
                v.t_crop_toggle(c);
                return Some(1.2);
            }
            if shoot(c, "e11_crop_open") {
                return Some(0.4);
            }
            log(&format!("crop bar, nothing changed: {}", v.t_crop_row(c.ui)));
            v.t_crop_set(c, [0.15, 0.1, 0.6, 0.7], 0);
            next();
            Some(0.8)
        }
        11 => {
            if shoot(c, "e12_crop_changed") {
                return Some(0.4);
            }
            log(&format!("crop bar, a frame drawn: {}", v.t_crop_row(c.ui)));
            v.t_crop_click(c, "Shape");
            next();
            Some(0.6)
        }
        12 => {
            if shoot(c, "e13_crop_shape") {
                return Some(0.4);
            }
            log(&format!("the Shape menu: {}", menu_text(v, c)));
            c.ui.close_menu();
            v.t_crop_toggle(c);
            next();
            Some(1.0)
        }
        13 => {
            if c.ui.open_menu.is_none() {
                v.t_act(c, "videomore");
                return Some(0.6);
            }
            if shoot(c, "e14_video_menu") {
                return Some(0.4);
            }
            log(&format!("the video's ... menu: {}", menu_text(v, c)));
            c.ui.close_menu();
            // (round 5) the cards after Send to Discord and after a GIF: 4 s of the clip each
            v.t_do(c, "trim");
            next();
            Some(1.2)
        }
        14 | 16 => {
            if v.t_trim().is_none() {
                v.t_do(c, "trim");
                return Some(1.2);
            }
            v.t_trim_set(c, 2.0, 6.0);
            v.t_trim_menu(c, if ph == 14 { 20 + 20 } else { 10 + 320 });
            next();
            Some(0.5)
        }
        15 | 17 => {
            if v.t_job().0 {
                return Some(0.2);
            }
            let n = if ph == 15 { "e15_card_discord" } else { "e16_card_gif" };
            if shoot(c, n) {
                return Some(0.4);
            }
            log(&format!("the card after {}: {} | buttons: {}", if ph == 15 { "Send to Discord" } else { "a GIF" }, v.t_card_text(c), v.t_card_buttons(c.ui)));
            if ph == 15 {
                next();
                return Some(0.5);
            }
            log("end");
            util::log("test edshots end");
            c.acts.push(Act::Close);
            Some(30.0)
        }
        _ => Some(1.0),
    }
}
