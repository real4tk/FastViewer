// `--test watch4a --do grid|menu|edit|strip --hold <s>` (phase 4a, the real-screen batch): the window is shown and
// the REAL mouse acts on it (tests\probe --script; it presses only while this window is under the pointer). The app
// does one thing at the start (`--do`), writes the screen points the probe needs into files in --out, and logs its
// state four times a second, so the log says what the real clicks, wheel notches and drags did.
use crate::anim;
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::sync::Mutex;
use windows::Win32::Foundation::{HWND, POINT};
use windows::Win32::Graphics::Gdi::ClientToScreen;

static T0: Mutex<(f64, u64, String)> = Mutex::new((0.0, 0, String::new()));

fn log(s: &str) {
    util::log(&format!("test watch4a: {s}"));
}

/// Writes a client point (DIPs) as a screen point "x,y" into <out>\<name>.txt.
fn put_point(v: &Viewer, c: &Ctx, name: &str, x: f32, y: f32) {
    let out = util::arg("--out").unwrap_or_else(|| ".".into());
    let mut p = POINT { x: ((x * c.ui.scale).round() as i32 + c.ui.origin_px.0), y: ((y * c.ui.scale).round() as i32 + c.ui.origin_px.1) };
    unsafe {
        let _ = ClientToScreen(HWND(v.t_hwnd() as _), &mut p);
    }
    let _ = std::fs::write(format!("{out}\\{name}.txt"), format!("{},{}", p.x, p.y));
}

fn grab(v: &Viewer, n: &str) {
    let out = util::arg("--out").unwrap_or_else(|| ".".into());
    let p = format!("{out}\\{n}.png");
    if !util::grab_window(HWND(v.t_hwnd() as _), &p) {
        log(&format!("grab {p} failed"));
    }
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let what = util::arg("--do").unwrap_or_default();
    let hold: f64 = util::arg("--hold").and_then(|s| s.parse().ok()).unwrap_or(10.0);
    let presents = c.gfx.stats.presents.load(std::sync::atomic::Ordering::Relaxed);
    if step == 1 {
        *T0.lock().unwrap() = (anim::clock(), presents, String::new());
        match what.as_str() {
            "grid" => v.t_act(c, "grid"),
            "edit" => v.t_edit_start(c),
            _ => {}
        }
        log(&format!("start: {what}; window {:.0} x {:.0} at scale {:.2}", c.ui.w, c.ui.h, c.ui.scale));
        return Some(0.6);
    }
    let (t0, p0, last) = T0.lock().unwrap().clone();
    let t = anim::clock() - t0;
    // the points the probe glides to, kept fresh while things move
    match what.as_str() {
        "grid" => {
            if let Some(r) = v.t_grid_tile_rect(c.ui, 3) {
                put_point(v, c, "pt_tile", r.cx(), r.cy());
            }
        }
        "menu" => {
            if let Some((x, y)) = c.ui.t_menu_row("View") {
                put_point(v, c, "pt_view", x, y);
            }
            if let Some((x, y)) = c.ui.t_sub_row("File info") {
                put_point(v, c, "pt_info", x, y);
            }
        }
        "edit" => {
            // the photo bar is taken by one of its buttons (a press anywhere on a bar drags the bar), and let go a
            // little off the corner's snap lines
            if let (Some(r), Some(b)) = (v.t_pill_rect(c.ui, "photo"), ["Info", "Fit", "Zoom", "Full screen"].iter().filter_map(|n| v.t_button_rect(c.ui, n)).find(|b| v.t_pill_rect(c.ui, "photo").map(|r| r.contains(b.cx(), b.cy())).unwrap_or(false))) {
                put_point(v, c, "pt_pill", b.cx(), b.cy());
                put_point(v, c, "pt_corner", 17.0 + b.cx() - r.x, c.ui.h - r.h - 17.0 + b.cy() - r.y);
            }
            // the name pill (it used to drag the window instead of moving), a button to right-click and the row to
            // pick in its menu, the card's grip
            if let Some(a) = v.t_pill_rect(c.ui, "name") {
                put_point(v, c, "pt_name", a.cx(), a.cy());
            }
            put_point(v, c, "pt_name_to", c.ui.w * 0.30, c.ui.h * 0.45);
            if let Some(b) = v.t_button_rect(c.ui, "Rotate right").or(v.t_button_rect(c.ui, "Delete")) {
                put_point(v, c, "pt_btn", b.cx(), b.cy());
            }
            if let Some((x, y)) = c.ui.t_menu_row("Remove from this bar") {
                put_point(v, c, "pt_row", x, y);
            }
            if let Some(b) = v.t_edit_card_part(c.ui, "grip") {
                put_point(v, c, "pt_grip", b.cx(), b.cy());
            }
            put_point(v, c, "pt_card_to", c.ui.w * 0.74, c.ui.h * 0.70);
        }
        "strip" => {
            if let Some(r) = v.t_strip_tile_rect(c.ui, 2) {
                put_point(v, c, "pt_strip", r.cx(), r.cy());
            }
        }
        _ => {}
    }
    let state = match what.as_str() {
        "grid" => {
            let g = v.t_grid(c.ui);
            let short: String = g.split(", thumbnails").next().unwrap_or("").to_string();
            format!("grid {short}; file {}", v.t_cur_name())
        }
        "menu" => format!("menu {}, side menu {}, info pane {}, file {}", c.ui.open_menu.is_some(), c.ui.sub_menu.is_some(), v.t_info_open(), v.t_cur_name()),
        "edit" => {
            // (the window's own place on the screen: nothing may drag it in the edit mode)
            let mut wr = windows::Win32::Foundation::RECT::default();
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(HWND(v.t_hwnd() as _), &mut wr);
            }
            format!("{}; window at {},{}; menu {}; photo bar {:?}; name pill {:?}; bars {}; overlaps {:?}", v.t_edit(c.ui), wr.left, wr.top, c.ui.open_menu.is_some(), v.t_pill_rect(c.ui, "photo").map(|r| (r.x.round(), r.y.round())), v.t_pill_rect(c.ui, "name").map(|r| (r.x.round(), r.y.round())), v.t_bar_buttons(c.ui), v.t_overlaps(c.ui))
        }
        "strip" => format!("file {}; {}", v.t_cur_name(), v.t_strip(c.ui)),
        _ => String::new(),
    };
    if state != last {
        log(&format!("{t:5.2} s: {state} (frames so far {})", presents - p0));
        T0.lock().unwrap().2 = state;
    }
    // a picture of the window itself (its own content, never the screen) a little before the end
    if (t - (hold - 1.0)).abs() < 0.13 {
        grab(v, &format!("w_{what}"));
    }
    if t >= hold {
        log(&format!("end after {t:.1} s, {} frames", presents - p0));
        util::log("test watch4a end");
        // the next test window of the batch may come to the front too: Windows lets only the first one (started
        // while nobody had typed or clicked for a while) take the foreground; one started after our own test clicks
        // opens behind the foreground app and loses "always on top", and the probe then refuses to press (30 Nov)
        unsafe {
            let _ = windows::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(windows::Win32::UI::WindowsAndMessaging::ASFW_ANY);
        }
        c.acts.push(Act::Close);
        return Some(10.0);
    }
    Some(0.25)
}
