// `--test keys4a` (phase 4a): the key table in the running viewer. Default keys do their actions, a key is changed
// through the real key box on Settings > Keyboard (click, press), a conflict takes the key from the other action,
// Alt combinations work, "Reset all" restores, the settings file gets 1.x's lines; shuffle; mouse button actions.
// Start it on a photo in a folder with at least 6 files (tests\photos). Hidden and silent.
use crate::ui::{Id, Kind, Ui};
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

fn log(s: &str) {
    util::log(&format!("test keys4a: {s}"));
}
fn check(what: &str, ok: bool, detail: &str) {
    log(&format!("{what}: {} {detail}", if ok { "ok" } else { "FAILED" }));
}
fn find(ui: &Ui, name: &str) -> Option<Id> {
    (0..ui.nodes.len()).find(|&i| ui.alive(i) && ui.nodes[i].name == name)
}
fn key_lines() -> String {
    let t = crate::settings::all_text();
    let v: Vec<&str> = t.lines().filter(|l| l.starts_with("key.") || l.starts_with("mouse.")).collect();
    v.join(" ; ")
}
fn k(v: &mut Viewer, c: &mut Ctx, vk: u16) -> bool {
    v.t_key(c, vk, false, false)
}
/// Clicks a key box and presses a key in it (as the window would: the UI first).
fn set_box(c: &mut Ctx, name: &str, vk: u16, shift: bool, ctrl: bool, alt: bool) -> bool {
    let Some(id) = find(c.ui, name) else { return false };
    c.ui.set_focus(Some(id));
    c.ui.activate(id);
    let listening = matches!(&c.ui.n(id).kind, Kind::KeyBox { listening: true, .. });
    if alt { c.ui.key_sys(vk, shift, ctrl) } else { c.ui.key_down(vk, shift, ctrl) };
    listening
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    match step {
        1 => {
            for l in crate::keys::self_test() {
                log(&format!("table: {l}"));
            }
            let n0 = v.t_cur_name();
            k(v, c, VK_RIGHT.0);
            let n1 = v.t_cur_name();
            k(v, c, VK_NEXT.0);
            let n2 = v.t_cur_name();
            k(v, c, VK_LEFT.0);
            let n3 = v.t_cur_name();
            check("Right, Page Down, Left", n1 != n0 && n2 != n1 && n3 == n1, &format!("({n0} -> {n1} -> {n2} -> {n3})"));
            k(v, c, VK_END.0);
            let last = v.t_cur_name();
            k(v, c, VK_HOME.0);
            let first = v.t_cur_name();
            check("End, Home", last != first && first == v.t_names(1)[0], &format!("({last}, {first})"));
            Some(0.3)
        }
        2 => {
            k(v, c, b'G' as u16);
            let open = v.t_grid(c.ui) != "closed";
            k(v, c, b'G' as u16);
            check("G opens the grid, G closes it", open && v.t_grid(c.ui) == "closed", "");
            let z0 = v.t_zoom_text(c.ui);
            k(v, c, VK_OEM_PLUS.0);
            k(v, c, VK_ADD.0);
            Some(0.5)
        }
        3 => {
            let z1 = v.t_zoom_text(c.ui);
            k(v, c, b'0' as u16);
            Some(0.5)
        }
        4 => {
            let z2 = v.t_zoom_text(c.ui);
            log(&format!("zoom after + and Num +, then 0 (fit): now {z2}"));
            k(v, c, b'X' as u16);
            let on = v.t_shuffle();
            let order: Vec<String> = v.t_names(6);
            let cur = v.t_cur_name();
            check("X: shuffle on, the file on screen stays and is first", on && order.first() == Some(&cur), &format!("(order now {:?})", order));
            k(v, c, VK_RIGHT.0);
            let nx = v.t_cur_name();
            check("next goes through the shuffled order", order.get(1) == Some(&nx), &format!("({nx})"));
            k(v, c, b'G' as u16);
            log(&format!("grid while shuffling: {:?} | {}", v.t_grid_count(c.ui), v.t_grid(c.ui)));
            k(v, c, VK_ESCAPE.0);
            k(v, c, b'X' as u16);
            let sorted: Vec<String> = v.t_names(3);
            check("X again: shuffle off, the folder's order is back", !v.t_shuffle() && v.t_cur_name() == nx, &format!("(first files {:?})", sorted));
            Some(0.3)
        }
        5 => {
            // Settings > Keyboard: the real boxes
            v.t_act(c, "settings");
            v.t_settings_page(c, 5);
            Some(0.4)
        }
        6 => {
            let has = find(c.ui, "Next file, key 2").is_some() && find(c.ui, "Reset all").is_some();
            check("the Keyboard page has a box per key and Reset all", has, "");
            // Next file: second key becomes N
            let l = set_box(c, "Next file, key 2", b'N' as u16, false, false, false);
            check("a click on a box makes it listen", l, "");
            Some(0.3)
        }
        7 => {
            check("Next file = Right, N", v.t_key_text("next") == "Right" && key_lines().contains("key.next=Right|N"), &format!("(lines: {})", key_lines()));
            // a conflict: G goes to File info (box 2); the grid loses its only key
            set_box(c, "File info, key 2", b'G' as u16, false, false, false);
            Some(0.3)
        }
        8 => {
            check("G moved to File info, the grid has no key", v.t_key_text("grid").is_empty() && key_lines().contains("key.info=I|G") && key_lines().contains("key.grid="), &format!("(lines: {}) (message: {:?})", key_lines(), c.ui.t_toast_text()));
            // Alt + I for the thumbnail strip (first box)
            set_box(c, "Thumbnail strip on/off, key 1", b'I' as u16, false, false, true);
            Some(0.3)
        }
        9 => {
            check("Alt+I for the strip", v.t_key_text("strip") == "Alt+I" && key_lines().contains("key.strip=Alt+I"), &format!("({})", v.t_key_text("strip")));
            // Delete on a listening box removes its key (Play / pause loses K, keeps Space)
            set_box(c, "Play / pause, key 2", VK_DELETE.0, false, false, false);
            Some(0.3)
        }
        10 => {
            check("Delete removes a key", key_lines().contains("key.play=Space") && !key_lines().contains("key.play=Space|K"), &format!("(lines: {})", key_lines()));
            // Esc while listening cancels (nothing changes)
            let before = key_lines();
            set_box(c, "Previous file, key 1", VK_ESCAPE.0, false, false, false);
            check("Esc cancels", key_lines() == before && v.t_settings_open(), "");
            // a punctuation key shows as the keyboard's character
            set_box(c, "Zoom in, key 1", VK_OEM_3.0, true, true, false);
            Some(0.3)
        }
        11 => {
            log(&format!("Ctrl+Shift+` shows as {:?}; line: {}", v.t_key_text("zoomIn"), key_lines().split(" ; ").find(|l| l.starts_with("key.zoomIn")).unwrap_or("")));
            v.t_close_settings(c);
            Some(0.3)
        }
        12 => {
            // the new keys work, the old ones are gone
            let n0 = v.t_cur_name();
            k(v, c, b'N' as u16);
            let n1 = v.t_cur_name();
            check("N goes to the next file", n1 != n0, "");
            k(v, c, b'G' as u16);
            let grid_closed = v.t_grid(c.ui) == "closed";
            let info = v.t_info_open();
            k(v, c, b'G' as u16);
            check("G is File info now (not the grid)", grid_closed && info && !v.t_info_open(), "");
            let s0 = v.s.strip;
            v.t_key_alt(c, b'I' as u16, false, false);
            let s1 = v.s.strip;
            v.t_key_alt(c, b'I' as u16, false, false);
            check("Alt+I switches the strip on and off", s1 != s0 && v.s.strip == s0, "");
            check("Alt + a key nobody has is left to Windows", !v.t_key_alt(c, VK_F4.0, false, false) && !v.t_key_alt(c, VK_SPACE.0, false, false), "");
            // the tooltip of the Delete button and the menu carry the key
            log(&format!("tooltip of Delete: {:?}", find(c.ui, "Delete").map(|i| c.ui.nodes[i].tip.clone())));
            v.t_act(c, "settings");
            v.t_settings_page(c, 5);
            Some(0.4)
        }
        13 => {
            if let Some(b) = find(c.ui, "Reset all") {
                c.ui.activate(b);
            }
            Some(0.4)
        }
        14 => {
            let lines = key_lines();
            check("Reset all: every key line is gone, defaults back", !lines.contains("key.") && v.t_key_text("grid") == "G" && v.t_key_text("strip").is_empty(), &format!("(lines: {lines})"));
            // Settings > Mouse: the middle button opens the grid
            v.t_settings_page(c, 6);
            Some(0.4)
        }
        15 => {
            let names: Vec<String> = ["Mouse wheel", "Back button", "Forward button", "Middle button", "Double-click the picture", "Click a video"].iter().filter(|n| find(c.ui, n).is_none()).map(|s| s.to_string()).collect();
            check("the Mouse page has its six rows", names.is_empty(), &format!("(missing {:?})", names));
            if let Some(d) = find(c.ui, "Middle button") {
                c.ui.events.push(crate::ui::Ev::Select(d, 9));
            }
            Some(0.3)
        }
        16 => {
            check("mouse.middle=grid is saved", key_lines().contains("mouse.middle=grid"), &format!("({})", key_lines()));
            v.t_close_settings(c);
            v.t_mouse(c, "middle");
            let open = v.t_grid(c.ui) != "closed";
            v.t_mouse(c, "back");
            check("the middle button opens the grid, the back button closes it", open && v.t_grid(c.ui) == "closed", "");
            let n0 = v.t_cur_name();
            v.t_mouse(c, "forward");
            check("the forward button goes to the next file", v.t_cur_name() != n0, "");
            Some(0.3)
        }
        _ => {
            util::log("test keys4a end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}

fn mlog(s: &str) {
    util::log(&format!("test menus4a: {s}"));
}
fn mcheck(what: &str, ok: bool, detail: &str) {
    mlog(&format!("{what}: {} {detail}", if ok { "ok" } else { "FAILED" }));
}
fn grab(v: &Viewer, n: &str) {
    let out = util::arg("--out").unwrap_or_else(|| ".".into());
    let p = format!("{out}\\{n}.png");
    if !util::grab_window(windows::Win32::Foundation::HWND(v.t_hwnd() as _), &p) {
        mlog(&format!("grab {p} failed"));
    }
}

/// `--test menus4a`: the "..." menus and the right-click menu from 1.x's lines. Start on tests\media3\a_photo.jpg
/// (the folder also holds zy_song.mp3 and zz_clip.mp4).
pub fn menus_script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    match step {
        1 => {
            mlog(&format!("photo, \"...\": {}", v.t_menu_text(c.ui, "top")));
            mlog(&format!("photo, right-click: {}", v.t_menu_text(c.ui, "right")));
            // 1.x's own test line: a switched-off item, an unknown id, a repeated one, a moved one
            v.t_set_menu_line("topMenu", Some("-grid,bogus,info,info,saveAs"));
            let t = v.t_menu_text(c.ui, "top");
            mcheck("topMenu=-grid,bogus,info,info,saveAs", !t.contains("All files") && t.find("File info").unwrap_or(999) < t.find("Save as").unwrap_or(0) && t.ends_with("Settings <Ctrl+,>"), &format!("({t})"));
            v.t_set_menu_line("topMenu", None);
            v.t_context(c);
            Some(0.4)
        }
        2 => {
            mcheck("right-click on a photo opens the menu", c.ui.open_menu.is_some(), "");
            grab(v, "m1_photo_right");
            c.ui.close_menu();
            // not while Settings or the grid is open, not while a press on the picture is held
            v.t_act(c, "settings");
            let in_settings = v.t_stage_menu_allowed(c.ui);
            v.t_close_settings(c);
            v.t_act(c, "grid");
            let in_grid = v.t_stage_menu_allowed(c.ui);
            v.t_act(c, "grid");
            mcheck("no right-click menu over Settings or the grid", !in_settings && !in_grid && v.t_stage_menu_allowed(c.ui), "");
            // to the video
            for _ in 0..v.t_files() {
                if v.t_cur_name().ends_with(".mp4") {
                    break;
                }
                v.t_step(c, 1);
            }
            Some(1.2)
        }
        3 => {
            mlog(&format!("video, \"...\": {}", v.t_menu_text(c.ui, "video")));
            let r = v.t_menu_text(c.ui, "right");
            mlog(&format!("video, right-click: {r}"));
            mcheck("video: Play, then the video's own, File and View side menus, then Settings", r.starts_with("Play") && r.contains("Repeat") && r.contains("File > (") && r.contains("View > (") && r.ends_with("Settings <Ctrl+,>") && r.find("Repeat").unwrap_or(999) < r.find("File > (").unwrap_or(0), "");
            v.t_press(c, true);
            let held = v.t_stage_menu_allowed(c.ui);
            v.t_press(c, false);
            mcheck("no menu while the left button is held on the video (hold for 2x)", !held && v.t_stage_menu_allowed(c.ui), "");
            v.t_set_menu_line("videoMenu", Some("loopA,-repeat,loopB"));
            let t = v.t_menu_text(c.ui, "video");
            mcheck("videoMenu=loopA,-repeat,loopB", !t.contains("Repeat") && t.starts_with("Loop from here"), &format!("({t})"));
            v.t_set_menu_line("videoMenu", None);
            v.t_context(c);
            Some(0.4)
        }
        4 => {
            grab(v, "m2_video_right");
            // keys: End (Settings), Up (View), Up (File), Right opens the side menu on its first row
            c.ui.key_down(VK_END.0, false, false);
            c.ui.key_down(VK_UP.0, false, false);
            c.ui.key_down(VK_UP.0, false, false);
            c.ui.key_down(VK_RIGHT.0, false, false);
            Some(0.4)
        }
        5 => {
            mcheck("Right on File opens its side menu", c.ui.sub_menu.is_some(), "");
            grab(v, "m3_video_right_file");
            // Left closes it, Right opens it again, Down + Enter picks its second row (Copy file path follows Copy)
            c.ui.key_down(VK_LEFT.0, false, false);
            let closed = c.ui.sub_menu.is_none() && c.ui.open_menu.is_some();
            c.ui.key_down(VK_RIGHT.0, false, false);
            c.ui.key_down(VK_DOWN.0, false, false);
            c.ui.key_down(VK_DOWN.0, false, false);
            mcheck("Left closes only the side menu", closed, "");
            c.ui.key_down(VK_RETURN.0, false, false);
            Some(0.4)
        }
        6 => {
            mcheck("Enter in the side menu picks and closes both", c.ui.open_menu.is_none() && c.ui.sub_menu.is_none(), &format!("(message: {:?})", c.ui.t_toast_text()));
            // the song
            for _ in 0..v.t_files() {
                if v.t_cur_name().ends_with(".mp3") {
                    break;
                }
                v.t_step(c, 1);
            }
            Some(1.0)
        }
        7 => {
            let r = v.t_menu_text(c.ui, "right");
            mlog(&format!("song, right-click: {r}"));
            mcheck("song: no picture items", !r.contains("Copy frame") && !r.contains("Previous frame") && !r.contains("Rotate") && !r.contains("Mini player"), "");
            Some(0.1)
        }
        _ => {
            util::log("test menus4a end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}
