// The edit mode's tests (phase 4a round 3). Hidden and silent; `--looks Halo` picks the look.
//   --test editmode   : the mode as the mouse and the keyboard use it: nothing drags the window, a bar taken by a
//                       button, grid and guides, undo / redo by Ctrl+Z / Ctrl+Y, the name pill, the right-click
//                       menus of a button and of a bar, the buttons panel, hiding and showing a bar, the card
//                       (moved, folded, remembered), many undos, leaving and coming back, reset.
//                       Start on tests\media3\a_photo.jpg.
//   --test editstress : random use (--seed N, --ops N; default 1, 140) with the rules checked after every step:
//                       no two bars on each other, none outside the window, none lost, the card and the window's
//                       buttons within reach. Drags (corners, onto other bars), the card, every menu row, the
//                       panel's switches and arrows, undo / redo runs, Esc, leaving and coming back, other window
//                       sizes, the next file (photo, video, song, long names), the mini player, full screen.
//                       Start it in a folder with all kinds of files (tests\media_edit).
//   --test editcheck  : the same rules right after a start with the settings a stress run left behind (a restart),
//                       then in the edit mode, then after Reset.
use crate::ui::{HitKind, Id, Ui};
use crate::util::{self, Rect};
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::sync::Mutex;
use windows::Win32::UI::Input::KeyboardAndMouse::VK_ESCAPE;

fn log(s: &str) {
    util::log(&format!("test edit: {s}"));
}
fn check(what: &str, ok: bool, detail: &str) {
    log(&format!("{what}: {} {detail}", if ok { "ok" } else { "FAILED" }));
}
fn mid(r: Rect) -> (f32, f32) {
    (r.cx(), r.cy())
}
fn find(ui: &Ui, name: &str) -> Option<Id> {
    (0..ui.nodes.len()).find(|&i| ui.alive(i) && ui.nodes[i].shown && ui.nodes[i].name == name)
}
fn grab(v: &Viewer, n: &str) {
    let out = util::arg("--out").unwrap_or_else(|| ".".into());
    let p = format!("{out}\\{n}.png");
    if !util::grab_window(windows::Win32::Foundation::HWND(v.t_hwnd() as _), &p) {
        log(&format!("grab {p} failed"));
    }
}
/// The settings file's bar lines (and the card's), as text.
fn lines(prefix: &str) -> String {
    let t = crate::settings::all_text();
    let mut v: Vec<&str> = t.lines().filter(|l| l.starts_with(prefix)).collect();
    v.sort();
    v.join(" ; ")
}
/// A key as the window passes it on: the control with the focus first, then the app.
fn key(v: &mut Viewer, c: &mut Ctx, vk: u16, shift: bool, ctrl: bool) {
    if !c.ui.key_down(vk, shift, ctrl) {
        v.t_key(c, vk, shift, ctrl);
    }
}
/// Is `name` one of the buttons in the bars' text ("[Open, Delete] [Copy]")?
fn has_button(bars: &str, name: &str) -> bool {
    bars.split(|ch| ch == '[' || ch == ']').flat_map(|g| g.split(", ")).any(|b| b.trim() == name)
}
/// A point where a press drags the window (None = nowhere).
fn caption_point(ui: &Ui) -> Option<(f32, f32)> {
    for y in [16.0f32, 28.0, 40.0] {
        let mut x = 8.0;
        while x < ui.w - 8.0 {
            if ui.hit_kind(x, y) == HitKind::Caption {
                return Some((x, y));
            }
            x += 6.0;
        }
    }
    None
}
/// A point beside every bar and the card.
pub fn free_point(v: &Viewer, ui: &Ui) -> Option<(f32, f32)> {
    let boxes: Vec<Rect> = v.t_pills(ui).iter().map(|p| p.1.inset(-8.0)).chain(v.t_edit_card(ui).map(|r| r.inset(-8.0))).collect();
    for fy in [0.5f32, 0.4, 0.6, 0.3, 0.7] {
        for fx in [0.5f32, 0.35, 0.65, 0.25, 0.75] {
            let (x, y) = (ui.w * fx, ui.h * fy);
            if !boxes.iter().any(|b| b.contains(x, y)) {
                return Some((x, y));
            }
        }
    }
    None
}
/// The middle of a button that is on the bar `r` (a press there must drag the whole bar).
fn on_bar(v: &Viewer, ui: &Ui, r: Rect) -> (f32, f32) {
    ["Info", "Fit", "Zoom", "Full screen", "All files", "Previous", "Next"].iter().filter_map(|n| v.t_button_rect(ui, n)).map(mid).find(|p| r.contains(p.0, p.1)).unwrap_or((r.cx(), r.cy()))
}

#[derive(Default, Clone)]
struct St {
    /// The bar the drags are done with, where the pointer is, where in the bar it holds it.
    pill: String,
    last: (f32, f32),
    off: (f32, f32),
    start: Option<Rect>,
    text: String,
    text2: String,
    lines0: String,
    lines1: String,
    undo: String,
    card: Option<Rect>,
    upped: bool,
}
static ST: Mutex<Option<St>> = Mutex::new(None);
fn st<R>(f: impl FnOnce(&mut St) -> R) -> R {
    let mut g = ST.lock().unwrap();
    f(g.get_or_insert_with(Default::default))
}
/// "undo 3 redo 0" out of the mode's state text.
fn undo_part(state: &str) -> String {
    state.split("; ").find(|p| p.starts_with("undo ")).unwrap_or("").to_string()
}

/// `--test editmode`.
pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let look = v.test.as_ref().and_then(|t| t.first_look()).unwrap_or("Halo");
    let (w, h) = (c.ui.w, c.ui.h);
    match step {
        1 => {
            v.t_set_look(c, look);
            Some(0.5)
        }
        2 => {
            let cap = caption_point(c.ui);
            check("outside the edit mode the window can be dragged by its top", cap.is_some(), "");
            v.t_edit_start(c);
            Some(0.4)
        }
        3 => {
            log(&format!("look {look}, window {w:.0} x {h:.0}: {}", v.t_edit(c.ui)));
            grab(v, &format!("e1_start_{look}"));
            check("nothing overlaps at the start", v.t_overlaps(c.ui).is_empty(), &format!("{:?}", v.t_overlaps(c.ui)));
            let card = v.t_edit_card(c.ui).unwrap_or_default();
            let on_a_bar = v.t_pills(c.ui).iter().any(|p| p.1.x < card.r() && card.x < p.1.r() && p.1.y < card.b() && card.y < p.1.b());
            check("the card is a small pill, on no bar, away from the middle of the picture", card.h <= 50.0 && card.w <= 330.0 && !on_a_bar && (card.b() < h * 0.42 || card.y > h * 0.58), &format!("({:.0},{:.0} {:.0}x{:.0})", card.x, card.y, card.w, card.h));
            check("in the edit mode nothing drags the window", caption_point(c.ui).is_none(), &format!("({:?})", caption_point(c.ui)));
            st(|s| s.lines0 = lines("bar."));
            // a floating bar taken by one of its BUTTONS: the whole bar comes along
            let pills = v.t_pills(c.ui);
            let Some(p) = ["photo", "video", "previous"].iter().find_map(|id| pills.iter().find(|p| p.0 == *id && p.2)) else {
                log("no bar floats in this look");
                return Some(0.1);
            };
            let r = p.1;
            let from = on_bar(v, c.ui, r);
            let bars = v.t_bar_buttons(c.ui);
            st(|s| {
                s.pill = p.0.to_string();
                s.off = (from.0 - r.x, from.1 - r.y);
                s.start = Some(r);
                s.text = bars;
            });
            // held somewhere in the upper left part, off every line
            let to = (301.0 + from.0 - r.x, 203.0 + from.1 - r.y);
            v.t_drag_hold(c, from, to);
            st(|s| s.last = to);
            Some(0.3)
        }
        4 => {
            if let Some(r) = v.t_edit_held() {
                let (g, gx, gy) = v.t_edit_guides(c.ui);
                check("while a bar is dragged the grid shows", g > 0.9, &format!("(grid {g})"));
                let on = |a: f32| (a / 12.0 - (a / 12.0).round()).abs() < 0.01;
                // (the grid is counted from the nearer side of the window: a bar whose middle is in the right or lower
                // half sits with its right / lower edge on it. 30 Nov 2026: the bottom bar got 8 wider (a wider zoom
                // box), its middle crossed to the right half, and this check, which only looked at the left edge, failed)
                let (fx, fy) = (c.ui.w - r.r(), c.ui.h - r.b());
                check("the held bar sits on the grid or on a guide", (on(r.x) || on(fx) || gx.is_some()) && (on(r.y) || on(fy) || gy.is_some()), &format!("(at {:.1}, {:.1}, from the right {fx:.1}, from below {fy:.1}; guides {gx:?} {gy:?})", r.x, r.y));
                grab(v, &format!("e2_held_{look}"));
                let s = st(|s| s.clone());
                let to = (w / 2.0 - r.w / 2.0 + s.off.0 + 3.0, h / 2.0 - r.h / 2.0 + s.off.1 - 2.0);
                v.t_drag_on(c, s.last, to);
                st(|s| s.last = to);
            } else {
                check("a press on a bar's button takes the bar", false, "(nothing is held)");
            }
            Some(0.3)
        }
        5 => {
            if let Some(r) = v.t_edit_held() {
                let (_, gx, gy) = v.t_edit_guides(c.ui);
                check("near the middle it snaps to both centre lines, and both guide lines show there", (r.cx() - w / 2.0).abs() < 0.6 && (r.cy() - h / 2.0).abs() < 0.6 && gx.map(|x| (x - w / 2.0).abs() < 0.6).unwrap_or(false) && gy.map(|y| (y - h / 2.0).abs() < 0.6).unwrap_or(false), &format!("(middle at {:.1}, {:.1} of {:.1}, {:.1}; guides {gx:?} {gy:?})", r.cx(), r.cy(), w / 2.0, h / 2.0));
                grab(v, &format!("e3_centre_{look}"));
                let s = st(|s| s.clone());
                let to = (17.0 + s.off.0, h - r.h - 18.0 + s.off.1);
                v.t_drag_on(c, s.last, to);
                v.t_drag_drop(c, to);
            }
            Some(0.5)
        }
        6 => {
            let s = st(|s| s.clone());
            if let Some(r) = v.t_pill_rect(c.ui, &s.pill) {
                check("the bar snapped into the corner: 12 from the bottom; 12 from the left or in line with a neighbour", (r.x - 12.0).abs() < 0.6 || (r.x - 16.0).abs() < 0.6 || (r.x - 8.0).abs() < 0.6, &format!("(at {:.0}, {:.0}, {:.0} x {:.0}; bottom gap {:.0})", r.x, r.y, r.w, r.h, h - r.b()));
                check("taking it by a button moved the bar, not the button", v.t_bar_buttons(c.ui) == s.text, &format!("({})", v.t_bar_buttons(c.ui)));
                let (g, gx, gy) = v.t_edit_guides(c.ui);
                check("after the drop the grid goes and no guide line stays", g < 0.1 && gx.is_none() && gy.is_none(), &format!("(grid {g}, {gx:?} {gy:?})"));
                check("the move is one undo step", v.t_edit(c.ui).contains("undo 1 redo 0"), &format!("({})", v.t_edit(c.ui)));
                st(|s| s.card = v.t_pill_rect(c.ui, &s.pill));
                key(v, c, b'Z' as u16, false, true);
            }
            Some(0.4)
        }
        7 => {
            let s = st(|s| s.clone());
            if let (Some(r), Some(r0)) = (v.t_pill_rect(c.ui, &s.pill), s.start) {
                check("Ctrl+Z puts the bar back where it was", (r.x - r0.x).abs() < 0.6 && (r.y - r0.y).abs() < 0.6 && v.t_edit(c.ui).contains("undo 0 redo 1"), &format!("(at {:.0}, {:.0}, was {:.0}, {:.0}; {})", r.x, r.y, r0.x, r0.y, v.t_edit(c.ui)));
                key(v, c, b'Y' as u16, false, true);
            }
            Some(0.4)
        }
        8 => {
            let s = st(|s| s.clone());
            if let (Some(r), Some(r1)) = (v.t_pill_rect(c.ui, &s.pill), s.card) {
                check("Ctrl+Y moves it again", (r.x - r1.x).abs() < 0.6 && (r.y - r1.y).abs() < 0.6 && v.t_edit(c.ui).contains("undo 1 redo 0"), &format!("(at {:.0}, {:.0}; {})", r.x, r.y, v.t_edit(c.ui)));
            }
            // the name pill (it used to drag the window instead of moving)
            match v.t_pill_rect(c.ui, "name") {
                Some(n) => {
                    st(|s| s.start = Some(n));
                    v.t_drag(c, mid(n), (w * 0.62, h * 0.42));
                }
                None => st(|s| s.start = None),
            }
            Some(0.5)
        }
        9 => {
            if let (Some(n0), Some(n)) = (st(|s| s.start), v.t_pill_rect(c.ui, "name")) {
                check("the name pill moves like any other bar", (n.cx() - n0.cx()).abs() + (n.cy() - n0.cy()).abs() > 60.0 && lines("bar.").contains(".name.at="), &format!("(from {:.0},{:.0} to {:.0},{:.0}; {})", n0.x, n0.y, n.x, n.y, lines("bar.")));
            }
            check("nothing overlaps after the moves", v.t_overlaps(c.ui).is_empty(), &format!("{:?}", v.t_overlaps(c.ui)));
            // a right-click on a button
            let Some((name, r)) = ["Copy", "Rotate right", "Delete", "Slideshow", "Fit"].iter().find_map(|n| v.t_button_rect(c.ui, n).map(|r| (*n, r))) else {
                log("no button to right-click");
                return Some(0.1);
            };
            let bars = v.t_bar_buttons(c.ui);
            let menu = v.t_edit_context(c, r.cx(), r.cy());
            check("a right-click on a button: its rows, then the bar's", menu.contains(&format!("[{name}]")) && (menu.contains("Move left") || menu.contains("Move right")) && menu.contains("Remove from this bar") && menu.contains("Buttons...") && !menu.contains("(off)"), &format!("({menu})"));
            st(|s| {
                s.text = name.to_string();
                s.text2 = bars;
                s.last = (r.cx(), r.cy());
            });
            let ok = v.t_edit_pick(c, "Remove from this bar");
            check("\"Remove from this bar\" can be picked", ok, "");
            Some(0.4)
        }
        10 => {
            let s = st(|s| s.clone());
            check(&format!("{} is off the bars", s.text), !has_button(&v.t_bar_buttons(c.ui), &s.text), &format!("({})", v.t_bar_buttons(c.ui)));
            // the bar's own menu at the same place -> Buttons...
            let menu = v.t_edit_context(c, s.last.0, s.last.1);
            check("a right-click on the bar: its menu", menu.contains("Buttons..."), &format!("({menu})"));
            v.t_edit_pick(c, "Buttons...");
            Some(0.3)
        }
        11 => {
            let s = st(|s| s.clone());
            match v.t_edit_panel(c.ui) {
                Some((r, rows)) => {
                    check("the buttons panel is open, inside the window, with the removed button switched off", r.x >= 0.0 && r.y >= 0.0 && r.r() <= w && r.b() <= h && rows.iter().any(|(n, on)| *n == s.text && !*on), &format!("({:.0},{:.0} {:.0}x{:.0}; {rows:?})", r.x, r.y, r.w, r.h));
                    grab(v, &format!("e5_panel_{look}"));
                    if let Some(id) = v.t_edit_panel_ctl(&s.text, 2) {
                        c.ui.activate(id);
                    }
                }
                None => check("the buttons panel opens", false, &format!("({})", v.t_edit(c.ui))),
            }
            Some(0.4)
        }
        12 => {
            let s = st(|s| s.clone());
            let rows = v.t_edit_panel(c.ui).map(|p| p.1).unwrap_or_default();
            check(&format!("its switch puts {} back on the bar, the panel stays open", s.text), has_button(&v.t_bar_buttons(c.ui), &s.text) && rows.iter().any(|(n, on)| *n == s.text && *on), &format!("({}) {rows:?}", v.t_bar_buttons(c.ui)));
            // one place earlier
            let bars = v.t_bar_buttons(c.ui);
            let up = v.t_edit_panel_ctl(&s.text, 0).filter(|id| c.ui.nodes[*id].enabled);
            st(|x| {
                x.text2 = bars;
                x.upped = up.is_some();
            });
            if let Some(id) = up {
                c.ui.activate(id);
            }
            Some(0.4)
        }
        13 => {
            let s = st(|s| s.clone());
            if s.upped {
                check("the panel's arrow moves the button on the bar", v.t_bar_buttons(c.ui) != s.text2 && has_button(&v.t_bar_buttons(c.ui), &s.text), &format!("({} -> {})", s.text2, v.t_bar_buttons(c.ui)));
            }
            key(v, c, VK_ESCAPE.0, false, false);
            Some(0.3)
        }
        14 => {
            check("Esc closes the panel first, the mode stays", v.t_edit(c.ui).contains("panel none") && v.t_edit(c.ui) != "off", &format!("({})", v.t_edit(c.ui)));
            // hide a bar from its menu
            let pills = v.t_pills(c.ui);
            let Some(p) = ["previous", "photo", "file"].iter().find_map(|id| pills.iter().find(|p| p.0 == *id)) else { return Some(0.1) };
            st(|s| {
                s.text = p.0.to_string();
                s.undo = undo_part(&v.t_edit(c.ui));
            });
            let menu = v.t_edit_context(c, p.1.cx(), p.1.cy());
            let ok = v.t_edit_pick(c, "Hide this bar");
            check("\"Hide this bar\" can be picked", ok, &format!("({menu})"));
            Some(0.4)
        }
        15 => {
            let s = st(|s| s.clone());
            check(&format!("the bar \"{}\" is hidden, as one more undo step", s.text), !v.t_pills(c.ui).iter().any(|p| p.0 == s.text) && undo_part(&v.t_edit(c.ui)) != s.undo, &format!("({})", v.t_edit(c.ui)));
            grab(v, &format!("e6_hidden_{look}"));
            // beside the bars: the list of bars, where it is shown again
            match free_point(v, c.ui) {
                Some((x, y)) => {
                    let menu = v.t_edit_context(c, x, y);
                    let label = v.t_pill_label(c.ui, &s.text);
                    check("a right-click beside the bars: the bars with their ticks, undo, reset, Done", menu.contains("[Bars]") && menu.contains(&format!("{label} [ ]")) && menu.contains("Undo") && menu.contains("Choose buttons") && menu.contains("Reset all bars") && menu.contains("Done"), &format!("({menu})"));
                    let ok = v.t_edit_pick(c, &label);
                    check("the hidden bar's row can be picked", ok, "");
                }
                None => log("no free point beside the bars"),
            }
            Some(0.4)
        }
        16 => {
            let s = st(|s| s.clone());
            check("the bar shows again", v.t_pills(c.ui).iter().any(|p| p.0 == s.text), &format!("({:?})", v.t_pills(c.ui).iter().map(|p| p.0).collect::<Vec<_>>()));
            check("nothing overlaps", v.t_overlaps(c.ui).is_empty(), &format!("{:?}", v.t_overlaps(c.ui)));
            // the card: taken by its grip and put somewhere else
            if let Some(g) = v.t_edit_card_part(c.ui, "grip") {
                let card = v.t_edit_card(c.ui).unwrap_or_default();
                let to = (w * 0.70, h * 0.64);
                st(|s| s.last = (to.0 - (g.cx() - card.x), to.1 - (g.cy() - card.y)));
                v.t_drag(c, mid(g), to);
            }
            Some(0.3)
        }
        17 => {
            let s = st(|s| s.clone());
            let card = v.t_edit_card(c.ui).unwrap_or_default();
            check("the card goes where it is dragged, stays inside the window, and its place is saved", (card.x - s.last.0.clamp(4.0, w - card.w - 4.0)).abs() < 1.5 && (card.y - s.last.1.clamp(4.0, h - card.h - 4.0)).abs() < 1.5 && card.x >= 0.0 && card.r() <= w && card.b() <= h && lines("editCard=").contains("editCard="), &format!("(card {:.0},{:.0} {:.0}x{:.0}; wanted {:.0},{:.0}; {})", card.x, card.y, card.w, card.h, s.last.0, s.last.1, lines("editCard")));
            st(|s| s.card = Some(card));
            match find(c.ui, "Collapse") {
                Some(b) => c.ui.activate(b),
                None => check("the card has a fold button", false, ""),
            }
            Some(0.3)
        }
        18 => {
            let card = v.t_edit_card(c.ui).unwrap_or_default();
            check("folded: a small Done pill", card.w < 170.0 && v.t_edit(c.ui).contains("folded") && v.t_edit_card_part(c.ui, "done").is_some() && v.t_edit_card_part(c.ui, "undo").is_none(), &format!("({:.0}x{:.0}; {})", card.w, card.h, v.t_edit(c.ui)));
            grab(v, &format!("e8_folded_{look}"));
            if let Some(b) = find(c.ui, "Expand") {
                c.ui.activate(b);
            }
            Some(0.3)
        }
        19 => {
            check("unfolded again: undo, redo, the bars' menu, reset", v.t_edit_card_part(c.ui, "undo").is_some() && v.t_edit_card_part(c.ui, "redo").is_some() && v.t_edit_card_part(c.ui, "menu").is_some() && !v.t_edit(c.ui).contains("folded"), &format!("({})", v.t_edit(c.ui)));
            // many undos in a row: back to the very start
            st(|s| s.lines1 = lines("bar."));
            let mut n = 0;
            while !v.t_edit(c.ui).contains("undo 0 ") && n < 60 {
                key(v, c, b'Z' as u16, false, true);
                n += 1;
            }
            log(&format!("{n} times Ctrl+Z"));
            st(|s| s.text = n.to_string());
            Some(0.4)
        }
        20 => {
            let s = st(|s| s.clone());
            check("undone all the way: the bars' lines are as at the start, nothing overlaps", lines("bar.") == s.lines0 && v.t_overlaps(c.ui).is_empty() && v.t_bars_lost(c.ui).is_empty(), &format!("(now: {} | start: {})", lines("bar."), s.lines0));
            grab(v, &format!("e9_undone_{look}"));
            let mut n = 0;
            while !v.t_edit(c.ui).contains("redo 0;") && n < 60 {
                key(v, c, b'Z' as u16, true, true);
                n += 1;
            }
            check("as many redos as undos (Ctrl+Shift+Z)", n.to_string() == s.text, &format!("({n} of {})", s.text));
            Some(0.4)
        }
        21 => {
            let s = st(|s| s.clone());
            check("redone all the way: the lines are as before the undos, nothing overlaps", lines("bar.") == s.lines1 && v.t_overlaps(c.ui).is_empty() && v.t_bars_lost(c.ui).is_empty(), &format!("(now: {} | before: {})", lines("bar."), s.lines1));
            st(|x| {
                x.undo = undo_part(&v.t_edit(c.ui));
                x.card = v.t_edit_card(c.ui);
            });
            key(v, c, VK_ESCAPE.0, false, false);
            Some(0.3)
        }
        22 => {
            check("Esc leaves the edit mode", v.t_edit(c.ui) == "off", "");
            check("outside the mode the window can be dragged again", caption_point(c.ui).is_some() && !c.ui.no_caption, "");
            check("nothing overlaps outside the mode", v.t_overlaps(c.ui).is_empty(), &format!("{:?}", v.t_overlaps(c.ui)));
            grab(v, &format!("e10_left_{look}"));
            v.t_edit_start(c);
            Some(0.4)
        }
        23 => {
            let s = st(|s| s.clone());
            let card = v.t_edit_card(c.ui).unwrap_or_default();
            check("back in the mode: the undo steps are still there, the card is where it was left", undo_part(&v.t_edit(c.ui)) == s.undo && s.card.map(|r| (r.x - card.x).abs() < 1.5 && (r.y - card.y).abs() < 1.5).unwrap_or(false), &format!("({} / {}; card {:.0},{:.0})", v.t_edit(c.ui), s.undo, card.x, card.y));
            match find(c.ui, "Reset all bars") {
                Some(b) if c.ui.nodes[b].enabled => c.ui.activate(b),
                _ => check("Reset can be pressed", false, ""),
            }
            Some(0.4)
        }
        24 => {
            check("Reset: no bar line left, nothing overlaps", lines("bar.").is_empty() && v.t_overlaps(c.ui).is_empty() && v.t_bars_lost(c.ui).is_empty(), &format!("({})", lines("bar.")));
            grab(v, &format!("e11_reset_{look}"));
            key(v, c, b'Z' as u16, false, true);
            Some(0.4)
        }
        25 => {
            let s = st(|s| s.clone());
            check("Ctrl+Z brings the arrangement back after a Reset", lines("bar.") == s.lines1 && v.t_overlaps(c.ui).is_empty(), &format!("({})", lines("bar.")));
            // pictures of the two menus (a menu shows a moment after it opens)
            if let Some(r) = ["Rotate right", "Delete", "Open", "Info", "Fit"].iter().find_map(|n| v.t_button_rect(c.ui, n)) {
                v.t_edit_context(c, r.cx(), r.cy());
            }
            Some(0.45)
        }
        26 => {
            grab(v, &format!("e4_button_menu_{look}"));
            c.ui.close_menu();
            if let Some((x, y)) = free_point(v, c.ui) {
                v.t_edit_context(c, x, y);
            }
            Some(0.45)
        }
        27 => {
            grab(v, &format!("e7_bars_menu_{look}"));
            c.ui.close_menu();
            key(v, c, VK_ESCAPE.0, false, false);
            Some(0.3)
        }
        _ => {
            check("Esc leaves the edit mode", v.t_edit(c.ui) == "off", "");
            util::log("test editmode end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}

// ---------------------------------------------------------------------- the stress test
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn f(&mut self) -> f32 {
        (self.next() % 10000) as f32 / 10000.0
    }
    fn n(&mut self, n: usize) -> usize {
        if n == 0 { 0 } else { self.next() as usize % n }
    }
}
struct Stress {
    rng: Rng,
    done: usize,
    ops: usize,
    fails: usize,
    last: String,
    /// What must happen next before a random step: "unmini" (leave the mini player), "enter" (the mode again).
    pending: Vec<&'static str>,
    size0: (f32, f32),
    counts: std::collections::BTreeMap<&'static str, usize>,
}
static STRESS: Mutex<Option<Stress>> = Mutex::new(None);

/// The rules, checked after every step; each broken one is a line.
fn rules(v: &Viewer, c: &mut Ctx) -> Vec<String> {
    let mut out = Vec::new();
    let (w, h) = (c.ui.w, c.ui.h);
    let editing = v.t_edit(c.ui) != "off";
    if !editing && c.ui.no_caption {
        out.push("outside the edit mode the window can't be dragged".into());
    }
    if v.t_mini() {
        return out;
    }
    out.extend(v.t_overlaps(c.ui));
    out.extend(v.t_bars_lost(c.ui).into_iter().map(|b| format!("the bar {b} is lost (switched on, but not on screen)")));
    if editing {
        let card = v.t_edit_card(c.ui).unwrap_or_default();
        if card.x < -0.5 || card.y < -0.5 || card.r() > w + 0.5 || card.b() > h + 0.5 || card.w < 60.0 {
            out.push(format!("the card is outside the window ({:.0},{:.0} {:.0}x{:.0} in {w:.0}x{h:.0})", card.x, card.y, card.w, card.h));
        }
        let panel = v.t_edit_panel(c.ui).map(|p| p.0);
        if let Some(p) = panel {
            if p.x < -0.5 || p.y < -0.5 || p.r() > w + 0.5 || p.b() > h + 0.5 {
                out.push(format!("the buttons panel is outside the window ({:.0},{:.0} {:.0}x{:.0})", p.x, p.y, p.w, p.h));
            }
        }
        if panel.is_none() && c.ui.open_menu.is_none() {
            if let Some(d) = v.t_edit_card_part(c.ui, "done") {
                let hit = c.ui.hit(d.cx(), d.cy());
                if hit.map(|i| c.ui.nodes[i].name != "Done").unwrap_or(true) {
                    out.push("Done can't be reached".into());
                }
            }
        }
        for p in v.t_pills(c.ui) {
            if p.2 && p.1.x >= card.x && p.1.r() <= card.r() && p.1.y >= card.y && p.1.b() <= card.b() {
                out.push(format!("the bar {} is wholly under the card", p.0));
            }
        }
    }
    if !v.t_fullscreen() {
        match v.t_button_rect(c.ui, "Close") {
            Some(r) if r.x >= 0.0 && r.r() <= w + 0.5 && r.y >= 0.0 && r.b() <= h => {}
            other => out.push(format!("the window's Close button is not within reach ({other:?})")),
        }
    }
    out
}

/// `--test editstress`.
pub fn stress(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let look = v.test.as_ref().and_then(|t| t.first_look()).unwrap_or("Halo");
    if step == 1 {
        v.t_set_look(c, look);
        let seed = util::arg("--seed").and_then(|s| s.parse::<u64>().ok()).unwrap_or(1);
        let ops = util::arg("--ops").and_then(|s| s.parse::<usize>().ok()).unwrap_or(140);
        *STRESS.lock().unwrap() = Some(Stress { rng: Rng(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1), done: 0, ops, fails: 0, last: "start".into(), pending: vec!["enter"], size0: (c.ui.w, c.ui.h), counts: Default::default() });
        log(&format!("stress: look {look}, seed {seed}, {ops} steps, window {:.0} x {:.0} at scale {:.2}, {} files", c.ui.w, c.ui.h, c.ui.scale, v.t_files()));
        return Some(0.5);
    }
    let mut g = STRESS.lock().unwrap();
    let s = g.as_mut().unwrap();
    // the rules after what was just done
    if !v.t_shown_is_cur() || v.t_listing() {
        return None;
    }
    let broken = rules(v, c);
    if !broken.is_empty() {
        s.fails += broken.len();
        for b in broken.iter().take(6) {
            log(&format!("RULE BROKEN after step {} ({}), file {}, window {:.0}x{:.0}: {b}", s.done, s.last, v.t_cur_name().chars().take(24).collect::<String>(), c.ui.w, c.ui.h));
        }
        if s.fails <= 12 {
            grab(v, &format!("broken_{look}_{}", s.done));
        }
    }
    c.ui.close_menu();
    c.ui.events.clear();
    // what must come first
    if let Some(p) = s.pending.pop() {
        match p {
            "unmini" => {
                if v.t_mini() {
                    v.t_act(c, "mini");
                }
                s.last = "the mini player off".into();
                return Some(0.45);
            }
            _ => {
                if v.t_mini() {
                    s.pending.push("enter");
                    s.pending.push("unmini");
                    return Some(0.05);
                }
                v.t_edit_start(c);
                s.last = "the mode on".into();
                return Some(0.15);
            }
        }
    }
    if s.done >= s.ops {
        // the end: the normal window again, out of the mode
        if v.t_fullscreen() {
            v.t_edit_end(c);
            v.t_act(c, "full");
            s.last = "full screen off (the end)".into();
            return Some(0.5);
        }
        let editing = v.t_edit(c.ui) != "off";
        if editing {
            v.t_edit_end(c);
            s.last = "the mode off (the end)".into();
            return Some(0.3);
        }
        let n: Vec<String> = s.counts.iter().map(|(k, n)| format!("{k} {n}")).collect();
        log(&format!("stress: steps by kind: {}", n.join(", ")));
        log(&format!("stress: lines at the end: {} | {}", lines("bar."), lines("editCard")));
        log(&format!("stress {look}: {} steps, {} broken rules: {}", s.done, s.fails, if s.fails == 0 { "ok" } else { "FAILED" }));
        util::log("test editstress end");
        c.acts.push(Act::Close);
        return Some(10.0);
    }
    s.done += 1;
    let (w, h) = (c.ui.w, c.ui.h);
    let editing = v.t_edit(c.ui) != "off";
    if !editing {
        v.t_edit_start(c);
        s.last = "the mode on".into();
        return Some(0.15);
    }
    let roll = s.rng.n(100);
    let pills = v.t_pills(c.ui);
    let mut note = |s: &mut Stress, k: &'static str, what: String| {
        *s.counts.entry(k).or_insert(0) += 1;
        s.last = what;
    };
    match roll {
        0..=27 => {
            // drag a bar: anywhere, into a corner, onto another bar, far outside
            let movable: Vec<&(&str, Rect, bool)> = pills.iter().filter(|p| p.2).collect();
            if movable.is_empty() {
                note(s, "drag", "no bar to drag".into());
                return Some(0.02);
            }
            let p = movable[s.rng.n(movable.len())];
            let from = (p.1.x + 3.0 + s.rng.f() * (p.1.w - 6.0).max(1.0), p.1.y + 3.0 + s.rng.f() * (p.1.h - 6.0).max(1.0));
            let to = match s.rng.n(10) {
                0 => (4.0, 4.0),
                1 => (w - 4.0, 4.0),
                2 => (4.0, h - 4.0),
                3 => (w - 4.0, h - 4.0),
                4 | 5 => {
                    let o = &pills[s.rng.n(pills.len())];
                    (o.1.cx(), o.1.cy())
                }
                6 => (s.rng.f() * w * 3.0 - w, s.rng.f() * h * 3.0 - h),
                _ => (s.rng.f() * w, s.rng.f() * h),
            };
            v.t_drag(c, from, to);
            note(s, "drag", format!("{} dragged to {:.0},{:.0}", p.0, to.0, to.1));
            Some(0.07)
        }
        28..=34 => {
            if let Some(gr) = v.t_edit_card_part(c.ui, "grip") {
                let to = (s.rng.f() * w * 1.4 - w * 0.2, s.rng.f() * h * 1.4 - h * 0.2);
                v.t_drag(c, mid(gr), to);
                note(s, "card", format!("the card dragged to {:.0},{:.0}", to.0, to.1));
            }
            Some(0.05)
        }
        35..=56 => {
            // a right-click somewhere, and one of the menu's rows
            let (x, y) = if s.rng.n(10) < 7 && !pills.is_empty() {
                let p = &pills[s.rng.n(pills.len())];
                (p.1.x + s.rng.f() * p.1.w, p.1.y + s.rng.f() * p.1.h)
            } else {
                (s.rng.f() * w, s.rng.f() * h)
            };
            v.t_edit_context(c, x, y);
            let mut rows = v.t_open_menu_rows(c.ui);
            // (a reset of everything and Done come up less often: they end the fun)
            if s.rng.n(4) != 0 {
                rows.retain(|r| r != "Reset all bars" && r != "Done");
            }
            if rows.is_empty() {
                c.ui.close_menu();
                note(s, "menu", format!("a right-click at {x:.0},{y:.0}: nothing to pick"));
                return Some(0.03);
            }
            let row = rows[s.rng.n(rows.len())].clone();
            v.t_edit_pick(c, &row);
            note(s, "menu", format!("right-click at {x:.0},{y:.0} -> {row}"));
            Some(0.1)
        }
        57..=68 => {
            // the panel: a switch or an arrow; or open one
            match v.t_edit_panel(c.ui) {
                Some((_, rows)) if !rows.is_empty() => {
                    let (name, _) = rows[s.rng.n(rows.len())].clone();
                    let which = s.rng.n(3) as u8;
                    if let Some(id) = v.t_edit_panel_ctl(&name, which).filter(|id| c.ui.nodes[*id].enabled) {
                        c.ui.activate(id);
                    }
                    note(s, "panel", format!("the panel: {name} {}", ["up", "down", "switch"][which as usize]));
                }
                _ => {
                    if !pills.is_empty() {
                        let p = &pills[s.rng.n(pills.len())];
                        v.t_edit_context(c, p.1.cx(), p.1.cy());
                        v.t_edit_pick(c, "Buttons...");
                        note(s, "panel", format!("the panel of {} opened", p.0));
                    }
                }
            }
            Some(0.1)
        }
        69..=79 => {
            let n = 1 + s.rng.n(5);
            for _ in 0..n {
                key(v, c, b'Z' as u16, false, true);
            }
            note(s, "undo", format!("{n} x Ctrl+Z"));
            Some(0.1)
        }
        80..=85 => {
            let n = 1 + s.rng.n(3);
            for _ in 0..n {
                key(v, c, b'Y' as u16, false, true);
            }
            note(s, "redo", format!("{n} x Ctrl+Y"));
            Some(0.1)
        }
        86..=87 => {
            key(v, c, VK_ESCAPE.0, false, false);
            note(s, "esc", "Esc".into());
            Some(0.1)
        }
        88..=89 => {
            v.t_edit_end(c);
            s.pending.push("enter");
            note(s, "leave", "left the mode".into());
            Some(0.15)
        }
        90..=93 => {
            // another window size (also 420 wide and a big one)
            let sizes = [(420.0f32, 600.0f32), (560.0, 660.0), (800.0, 640.0), (1100.0, 700.0), (1500.0, 900.0), (1920.0, 1080.0), (s.size0.0, s.size0.1)];
            let (nw, nh) = sizes[s.rng.n(sizes.len())];
            let k = c.ui.scale;
            c.acts.push(Act::SetPos(windows::Win32::Foundation::RECT { left: 0, top: 0, right: (nw * k) as i32, bottom: (nh * k) as i32 }));
            note(s, "size", format!("the window made {nw:.0} x {nh:.0}"));
            Some(0.3)
        }
        94..=95 => {
            // the next file: a photo, a video, a song, a long name
            v.t_edit_end(c);
            v.t_step(c, 1);
            s.pending.push("enter");
            note(s, "file", "the next file".into());
            Some(0.5)
        }
        96 => {
            v.t_edit_end(c);
            v.t_act(c, "mini");
            s.pending.push("enter");
            s.pending.push("unmini");
            note(s, "mini", "the mini player on".into());
            Some(0.45)
        }
        97 => {
            v.t_edit_end(c);
            v.t_act(c, "full");
            s.pending.push("enter");
            note(s, "full", format!("full screen {}", if v.t_fullscreen() { "on" } else { "off" }));
            Some(0.5)
        }
        _ => {
            if let Some(b) = find(c.ui, "Collapse").or(find(c.ui, "Expand")) {
                c.ui.activate(b);
            }
            note(s, "fold", "the card folded / unfolded".into());
            Some(0.08)
        }
    }
}

/// `--test editcheck`: after a restart with the settings a stress run left.
pub fn check_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let look = v.test.as_ref().and_then(|t| t.first_look()).unwrap_or("Halo");
    match step {
        1 => {
            v.t_set_look(c, look);
            Some(0.5)
        }
        2 => {
            if !v.t_shown_is_cur() || v.t_listing() {
                return None;
            }
            log(&format!("restart: look {look}, window {:.0} x {:.0}; lines: {} | {}", c.ui.w, c.ui.h, lines("bar."), lines("editCard")));
            let b = rules(v, c);
            check("after a restart: no bar on another, outside the window or lost", b.is_empty(), &format!("{b:?}"));
            grab(v, &format!("r1_restart_{look}"));
            v.t_edit_start(c);
            Some(0.4)
        }
        3 => {
            let b = rules(v, c);
            check("in the edit mode after a restart: the rules hold, the card is within reach", b.is_empty(), &format!("{b:?} ({})", v.t_edit(c.ui)));
            grab(v, &format!("r2_edit_{look}"));
            match find(c.ui, "Reset all bars").filter(|b| c.ui.nodes[*b].enabled) {
                Some(b) => c.ui.activate(b),
                None => {
                    // (the card may be folded: the right-click menu has it too)
                    if let Some((x, y)) = free_point(v, c.ui) {
                        v.t_edit_context(c, x, y);
                        v.t_edit_pick(c, "Reset all bars");
                    }
                }
            }
            Some(0.4)
        }
        4 => {
            let b = rules(v, c);
            check("after Reset: the look's own bars, nothing overlaps, no line left", b.is_empty() && lines("bar.").is_empty(), &format!("{b:?} ({})", lines("bar.")));
            grab(v, &format!("r3_reset_{look}"));
            key(v, c, VK_ESCAPE.0, false, false);
            Some(0.3)
        }
        _ => {
            check("Esc leaves the edit mode", v.t_edit(c.ui) == "off", "");
            util::log("test editcheck end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}
