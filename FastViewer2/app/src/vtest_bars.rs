// `--test baredit` (phase 4a): Settings > Buttons. Switches a button off, moves one, switches a pill off, uses the
// ready sets and Reset through the page's real controls, and checks the bars on screen and the settings lines.
// (The edit mode's tests are in vtest_edit.rs.)
// Hidden and silent. Start on tests\media3\a_photo.jpg; `--looks Halo` picks the look.
use crate::ui::{Ev, Id, Kind, Ui};
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};

fn log(s: &str) {
    util::log(&format!("test baredit: {s}"));
}
fn check(what: &str, ok: bool, detail: &str) {
    log(&format!("{what}: {} {detail}", if ok { "ok" } else { "FAILED" }));
}
pub fn find(ui: &Ui, name: &str) -> Option<Id> {
    (0..ui.nodes.len()).find(|&i| ui.alive(i) && ui.nodes[i].name == name)
}
fn grab(v: &Viewer, n: &str) {
    let out = util::arg("--out").unwrap_or_else(|| ".".into());
    let p = format!("{out}\\{n}.png");
    if !util::grab_window(windows::Win32::Foundation::HWND(v.t_hwnd() as _), &p) {
        log(&format!("grab {p} failed"));
    }
}
fn bar_lines() -> String {
    let t = crate::settings::all_text();
    let v: Vec<&str> = t.lines().filter(|l| l.starts_with("bar.") || l.starts_with("topMenu") || l.starts_with("videoMenu")).collect();
    v.join(" ; ")
}
/// Flips a switch / presses a button by its name, as a click would.
fn press(c: &mut Ctx, name: &str) -> bool {
    match find(c.ui, name) {
        Some(id) if c.ui.nodes[id].enabled => {
            c.ui.activate(id);
            true
        }
        _ => false,
    }
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let look = v.test.as_ref().and_then(|t| t.first_look()).unwrap_or("Halo");
    let islands = matches!(look, "Halo" | "Glass");
    match step {
        1 => {
            v.t_set_look(c, look);
            Some(0.5)
        }
        2 => {
            log(&format!("look {look}; bars at the start: {}", v.t_bar_buttons(c.ui)));
            v.t_act(c, "settings");
            v.t_settings_page(c, 2);
            Some(0.6)
        }
        3 => {
            grab(v, &format!("b1_page_{look}"));
            check("the bars stay on screen behind the Buttons page", v.t_bar_buttons(c.ui).contains("Delete"), &format!("({})", v.t_bar_buttons(c.ui)));
            let pill = if islands { "File buttons (top left)" } else { "Top bar" };
            check("a switch per button", press(c, &format!("{pill}: Delete")), "");
            Some(0.4)
        }
        4 => {
            let b = v.t_bar_buttons(c.ui);
            check("Delete left its bar", !b.contains("Delete") && bar_lines().contains("bar."), &format!("({b}) ({})", bar_lines()));
            // Copy one place earlier
            check("an up button per row", press(c, "Move Copy left"), "");
            Some(0.4)
        }
        5 => {
            let b = v.t_bar_buttons(c.ui);
            let ok = match (b.find("Copy"), b.find("Open")) {
                (Some(cp), Some(_)) => b.find("Rotate right").map(|r| cp < r).unwrap_or(true),
                _ => false,
            };
            check("Copy moved earlier on its bar", ok, &format!("({b})"));
            grab(v, &format!("b2_changed_{look}"));
            // the whole photo bar off
            let name = if look == "Photos" || look == "Clean" || look == "Midnight" { "Show: Bottom bar" } else { "Show: Photo bar" };
            check("a switch per bar", press(c, name), "");
            Some(0.4)
        }
        6 => {
            let b = v.t_bar_buttons(c.ui);
            check("the photo bar is gone", !b.contains("Full screen") || islands && !b.contains("Zoom"), &format!("({b}) ({})", bar_lines()));
            check("ready set Minimal", press(c, "Minimal"), "");
            Some(0.4)
        }
        7 => {
            let b = v.t_bar_buttons(c.ui);
            check("Minimal: only More and the window's buttons are left of the top bars", b.contains("More") && b.contains("Close") && !b.contains("Open,") && !b.contains("Copy"), &format!("({b})"));
            grab(v, &format!("b3_minimal_{look}"));
            // the "..." menu now lists what was taken off under Hidden buttons
            v.t_close_settings(c);
            let m = v.t_menu_text(c.ui, "top");
            check("buttons taken off are under Hidden buttons in the menu", m.contains("[Hidden buttons]") && m.contains("Open..."), &format!("({m})"));
            v.t_act(c, "settings");
            Some(0.4)
        }
        8 => {
            check("ready set Essentials", press(c, "Essentials"), "");
            Some(0.4)
        }
        9 => {
            let b = v.t_bar_buttons(c.ui);
            check("Essentials: Open and Delete are back, Copy is not", b.contains("Open") && b.contains("Delete") && !b.contains("Copy"), &format!("({b})"));
            // the menus' editor: File info off, Delete up
            check("a switch per menu item", press(c, "Top \u{201C}...\u{201D} menu: File info"), "");
            Some(0.4)
        }
        10 => {
            press(c, "Move Delete up");
            Some(0.4)
        }
        11 => {
            let l = bar_lines();
            check("topMenu line: Delete before Show in folder, File info off", l.contains("topMenu=") && l.contains("-info") && l.find("delete").unwrap_or(999) < l.find("showInFolder").unwrap_or(0), &format!("({})", l.split(" ; ").find(|x| x.starts_with("topMenu")).unwrap_or("")));
            press(c, "Reset");
            Some(0.4)
        }
        12 => {
            // two buttons are called Reset (bars first, menus later): press what is left
            press(c, "Reset");
            Some(0.4)
        }
        13 => {
            let l = bar_lines();
            check("Reset (bars) and Reset (menus): no lines left", l.is_empty(), &format!("({l})"));
            log(&format!("bars at the end: {}", v.t_bar_buttons(c.ui)));
            grab(v, &format!("b4_reset_{look}"));
            v.t_close_settings(c);
            Some(0.3)
        }
        14 => {
            // 1.x's hide= line is honoured where a pill has no line of its own
            v.t_set_menu_line("hide", Some("CopyBtn,ZoomGroup,Arrows"));
            v.t_rebuild_bars(c);
            let b = v.t_bar_buttons(c.ui);
            check("1.x's hide=CopyBtn,ZoomGroup,Arrows", !b.contains("Copy") && !b.contains("Zoom in") && !b.contains("[Previous]") && !b.contains("[Next]"), &format!("({b})"));
            v.t_set_menu_line("hide", None);
            v.t_rebuild_bars(c);
            Some(0.2)
        }
        _ => {
            let _ = (Ev::Click(0), Kind::Spacer);
            util::log("test baredit end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}
