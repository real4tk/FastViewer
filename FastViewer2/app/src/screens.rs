// The screens (27 Dec 2026: the user has two now, 2560x1440 at 125% and 1920x1080 at 100% to its right). Everything that
// asks "which screen, how big, which scale" asks here, so a screen that is switched off can be tried without touching
// Windows' display settings (`GONE`, tests only).
use crate::util::ClampOk;
use windows::Win32::Foundation::{HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO};
use windows::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};
use windows::Win32::UI::WindowsAndMessaging::GetWindowRect;
use windows::core::BOOL;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Screen {
    pub mon: isize,
    /// The whole screen, and without the taskbar (pixels of the desktop).
    pub full: RECT,
    pub work: RECT,
    pub scale: f32,
}

/// Tests: the screens that count as switched off (their handles).
pub static GONE: std::sync::Mutex<Vec<isize>> = std::sync::Mutex::new(Vec::new());

pub fn all() -> Vec<Screen> {
    unsafe extern "system" fn one(m: HMONITOR, _: HDC, _: *mut RECT, l: LPARAM) -> BOOL {
        unsafe {
            let v = &mut *(l.0 as *mut Vec<Screen>);
            let mut mi = MONITORINFO { cbSize: std::mem::size_of::<MONITORINFO>() as u32, ..Default::default() };
            if GetMonitorInfoW(m, &mut mi).as_bool() {
                let (mut dx, mut dy) = (96u32, 96u32);
                let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
                v.push(Screen { mon: m.0 as isize, full: mi.rcMonitor, work: mi.rcWork, scale: dx.max(96) as f32 / 96.0 });
            }
            BOOL(1)
        }
    }
    let mut v: Vec<Screen> = Vec::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(one), LPARAM(&mut v as *mut _ as isize));
    }
    let gone = GONE.lock().map(|g| g.clone()).unwrap_or_default();
    if !gone.is_empty() && gone.len() < v.len() {
        v.retain(|s| !gone.contains(&s.mon));
    }
    if v.is_empty() {
        // (every screen away for a moment: Windows does that while it changes them)
        let r = RECT { left: 0, top: 0, right: 1920, bottom: 1080 };
        v.push(Screen { mon: 0, full: r, work: r, scale: 1.0 });
    }
    // the main screen first (its corner is the desktop's 0, 0)
    v.sort_by_key(|s| (s.full.left != 0 || s.full.top != 0) as u8);
    v
}

fn shared(a: &RECT, b: &RECT) -> i64 {
    let w = (a.right.min(b.right) - a.left.max(b.left)).max(0) as i64;
    let h = (a.bottom.min(b.bottom) - a.top.max(b.top)).max(0) as i64;
    w * h
}
fn far(r: &RECT, x: i32, y: i32) -> i64 {
    let dx = (r.left - x).max(x - r.right + 1).max(0) as i64;
    let dy = (r.top - y).max(y - r.bottom + 1).max(0) as i64;
    dx * dx + dy * dy
}

/// The screen a box is on: the one with most of it, or the nearest when it is on none.
pub fn pick(all: &[Screen], r: &RECT) -> Screen {
    let best = all.iter().max_by_key(|s| shared(r, &s.full)).copied().unwrap();
    if shared(r, &best.full) > 0 {
        return *all.iter().find(|s| shared(r, &s.full) == shared(r, &best.full)).unwrap();
    }
    let (x, y) = ((r.left + r.right) / 2, (r.top + r.bottom) / 2);
    *all.iter().min_by_key(|s| far(&s.full, x, y)).unwrap()
}
/// The scale things are drawn at on this screen (`--scale` in tests: the same everywhere).
pub fn drawn(s: &Screen) -> f32 {
    crate::window::forced_scale().unwrap_or(s.scale)
}
pub fn of_rect(r: &RECT) -> Screen {
    pick(&all(), r)
}
pub fn of_window(h: HWND) -> Screen {
    let mut r = RECT::default();
    unsafe {
        let _ = GetWindowRect(h, &mut r);
    }
    of_rect(&r)
}

/// The largest screen's size (nothing needs to be decoded bigger than that).
pub fn largest() -> (u32, u32) {
    all().iter().fold((640, 480), |m, s| (m.0.max((s.full.right - s.full.left) as u32), m.1.max((s.full.bottom - s.full.top) as u32)))
}

/// A box kept in DIPs (`bounds=`, `miniLeft=`...: pixels divided by the scale of the screen it was on, as 1.x writes
/// them) back in pixels. Which screen that was isn't in the file, so each is tried with its own scale: the one the box
/// then lies on is right. When none fits (that screen is gone) the main screen's scale is used, as before.
pub fn from_dips(all: &[Screen], b: (f64, f64, f64, f64)) -> (RECT, Screen) {
    let at = |s: &Screen| {
        let k = s.scale as f64;
        let (x, y) = ((b.0 * k).round() as i32, (b.1 * k).round() as i32);
        RECT { left: x, top: y, right: x + (b.2 * k).round() as i32, bottom: y + (b.3 * k).round() as i32 }
    };
    let area = |r: &RECT| ((r.right - r.left) as i64 * (r.bottom - r.top) as i64).max(1);
    let fits = all.iter().map(|s| (shared(&at(s), &s.full) as f64 / area(&at(s)) as f64, s)).fold((0.0, &all[0]), |m, x| if x.0 > m.0 + 0.02 { x } else { m });
    if fits.0 > 0.0 {
        return (at(fits.1), *fits.1);
    }
    let r = at(&all[0]);
    (r, pick(all, &r))
}

/// A box that belongs to another screen (or to none any more) at the same place on this one: its size goes with the
/// scale, it is never bigger than the screen and stays inside it.
pub fn carry(r: &RECT, from: &Screen, to: &Screen) -> RECT {
    let k = to.scale / from.scale;
    let (tw, th) = (to.work.right - to.work.left, to.work.bottom - to.work.top);
    let w = (((r.right - r.left) as f32 * k).round() as i32).min(tw);
    let h = (((r.bottom - r.top) as f32 * k).round() as i32).min(th);
    // (as far along the free room as it was there)
    let share = |at: i32, size: i32, a: i32, b: i32| ((at - a) as f32 / ((b - a - size).max(1)) as f32).clamp(0.0, 1.0);
    let fx = share(r.left, r.right - r.left, from.work.left, from.work.right);
    let fy = share(r.top, r.bottom - r.top, from.work.top, from.work.bottom);
    let x = (to.work.left + ((tw - w) as f32 * fx).round() as i32).clamp_ok(to.work.left, to.work.right - w);
    let y = (to.work.top + ((th - h) as f32 * fy).round() as i32).clamp_ok(to.work.top, to.work.bottom - h);
    RECT { left: x, top: y, right: x + w, bottom: y + h }
}

/// Enough of the box's top is on some screen to take hold of the window there.
pub fn reachable(all: &[Screen], r: &RECT) -> bool {
    let grip = RECT { left: r.left, top: r.top, right: r.right, bottom: r.top + 40 };
    all.iter().any(|s| {
        let w = grip.right.min(s.work.right) - grip.left.max(s.work.left);
        let h = grip.bottom.min(s.work.bottom) - grip.top.max(s.work.top);
        w >= 100.min(r.right - r.left) && h >= 16
    })
}

/// The place kept beside `bounds=` in 2.0's own file: the exact pixels and the screen they were on, good only while
/// `bounds=` still says the same (1.x may have moved the window since) and that screen is still there.
/// "<left>,<top>,<width>,<height>,<screen left>,<screen top>,<screen width>,<screen height>,<scale>|<bounds>"
pub fn exact_text(r: &RECT, s: &Screen, bounds: &str) -> String {
    let f = &s.full;
    format!("{},{},{},{},{},{},{},{},{}|{bounds}", r.left, r.top, r.right - r.left, r.bottom - r.top, f.left, f.top, f.right - f.left, f.bottom - f.top, s.scale)
}
pub fn exact(all: &[Screen], line: &str, bounds: &str) -> Option<(RECT, Screen)> {
    let (n, b) = line.split_once('|')?;
    let p: Vec<f64> = n.split(',').filter_map(|x| x.trim().parse().ok()).filter(|x: &f64| x.is_finite() && x.abs() < 1e6).collect();
    if b != bounds || p.len() != 9 {
        return None;
    }
    let i = |k: usize| p[k] as i32;
    let s = all.iter().find(|s| (s.full.left, s.full.top, s.full.right - s.full.left, s.full.bottom - s.full.top) == (i(4), i(5), i(6), i(7)) && (s.scale as f64 - p[8]).abs() < 0.01)?;
    Some((RECT { left: i(0), top: i(1), right: i(0) + i(2), bottom: i(1) + i(3) }, *s))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sc(mon: isize, l: i32, t: i32, w: i32, h: i32, scale: f32) -> Screen {
        Screen { mon, full: RECT { left: l, top: t, right: l + w, bottom: t + h }, work: RECT { left: l, top: t, right: l + w, bottom: t + h - 40 }, scale }
    }
    fn user() -> Vec<Screen> {
        vec![sc(1, 0, 0, 2560, 1440, 1.25), sc(2, 2560, 162, 1920, 1080, 1.0)]
    }
    fn dips(r: &RECT, s: f64) -> (f64, f64, f64, f64) {
        (r.left as f64 / s, r.top as f64 / s, (r.right - r.left) as f64 / s, (r.bottom - r.top) as f64 / s)
    }
    fn b(l: i32, t: i32, w: i32, h: i32) -> RECT {
        RECT { left: l, top: t, right: l + w, bottom: t + h }
    }

    #[test]
    fn a_window_comes_back_to_the_screen_it_was_closed_on() {
        let v = user();
        for r in [b(100, 80, 1100, 700), b(1400, 700, 1100, 700), b(1300, 300, 1200, 900)] {
            let (g, s) = from_dips(&v, dips(&r, 1.25));
            assert_eq!((s.mon, g), (1, r), "{r:?}");
        }
        for r in [b(2560, 162, 900, 600), b(2700, 300, 1100, 700), b(3500, 600, 960, 600), b(2600, 700, 1800, 500)] {
            let (g, s) = from_dips(&v, dips(&r, 1.0));
            assert_eq!((s.mon, g), (2, r), "{r:?}");
        }
    }
    #[test]
    fn also_with_the_big_scale_on_the_right_or_the_second_screen_on_the_left() {
        let v = vec![sc(1, 0, 0, 1920, 1080, 1.0), sc(2, 1920, 0, 3840, 2160, 1.5)];
        let r = b(3200, 400, 1500, 900);
        let line = exact_text(&r, &v[1], "x");
        assert_eq!(exact(&v, &line, "x").map(|e| (e.0, e.1.mon)), Some((r, 2)));
        assert_eq!(exact(&v, &line, "y"), None);
        assert_eq!(exact(&v[..1], &line, "x"), None);
        let v = vec![sc(1, 0, 0, 2560, 1440, 1.25), sc(2, -1920, 0, 1920, 1080, 1.0)];
        let r = b(-1500, 100, 900, 600);
        assert_eq!(from_dips(&v, dips(&r, 1.0)).1.mon, 2);
    }
    #[test]
    fn a_box_goes_with_the_scale_and_stays_on_the_screen() {
        let v = user();
        let r = carry(&b(2560, 162, 1920, 1040), &v[1], &v[0]);
        assert_eq!((r.left, r.top, r.right - r.left, r.bottom - r.top), (0, 0, 2400, 1300));
        let r = carry(&b(1160, 700, 1400, 700), &v[0], &v[1]);
        assert_eq!((r.right, r.bottom, r.right - r.left), (4480, 1202, 1120));
        // (a box of a screen that is gone, off every screen)
        assert!(!reachable(&v[..1], &b(3000, 300, 900, 600)) && reachable(&v, &b(3000, 300, 900, 600)));
        assert_eq!(pick(&v[..1], &b(3000, 300, 900, 600)).mon, 1);
    }
}
