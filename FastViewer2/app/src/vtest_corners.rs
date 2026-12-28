// `--test cornersreal` (4 Dec 2026, the user's corner bars): a VISIBLE test (real screen, takes the focus: only in
// the batch the user said yes to). The window (a photo) sits on a plain green sheet; a small second window takes the
// focus when asked. For every look: a move (what the user saw as clean), then deactivate, activate, Alt+Tab away and
// back, minimize + restore, maximize + restore. After each, pixels just outside the window's visible shape are read
// from the screen: in a rounded (see-through) look they must be the sheet's green (the 8 px resize borders and the
// corners outside the curve); in every look they must equal what they were after the move in the same active state.
// `--corner-fix 0` brings back the old behaviour: that run must FAIL (the test of the test).
//   tests\visible-corners.sh
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::cell::RefCell;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{PCWSTR, w};

extern "system" fn plain_proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, wp, lp) }
}

const SHEET: (u8, u8, u8) = (40, 200, 60);

#[derive(Default)]
struct St {
    sheet: HWND,
    other: HWND,
    looks: Vec<String>,
    li: usize,
    sub: u32,
    base_active: Vec<(i32, i32, u32)>,
    base_inactive: Vec<(i32, i32, u32)>,
    bad: u32,
    checks: u32,
    /// samples taken after a restore (when does it clear?)
    rs: u32,
}

thread_local! { static ST: RefCell<St> = RefCell::new(St::default()); }
thread_local! { static SHEET_H: std::cell::Cell<isize> = const { std::cell::Cell::new(0) }; }

fn log(s: &str) {
    util::log(&format!("test cornersreal: {s}"));
}

fn pixel(x: i32, y: i32) -> u32 {
    unsafe {
        let dc = GetDC(None);
        let c = GetPixel(dc, x, y).0;
        ReleaseDC(None, dc);
        c
    }
}

fn near(a: u32, b: u32, tol: i32) -> bool {
    (0..3).all(|i| (((a >> (i * 8)) & 0xff) as i32 - ((b >> (i * 8)) & 0xff) as i32).abs() <= tol)
}

fn sheet_rgb() -> u32 {
    SHEET.0 as u32 | (SHEET.1 as u32) << 8 | (SHEET.2 as u32) << 16
}

/// The points just outside the visible window: the left / right / bottom 8 px resize borders (3 px out) and, when the
/// window is rounded, the four corners just inside the client rectangle but outside the curve.
fn points(h: HWND) -> Vec<(i32, i32)> {
    unsafe {
        let mut cr = RECT::default();
        let _ = GetClientRect(h, &mut cr);
        let mut o = POINT::default();
        let _ = ClientToScreen(h, &mut o);
        let (x0, y0, x1, y1) = (o.x, o.y, o.x + cr.right, o.y + cr.bottom);
        let r = crate::window::ROUND.with(|c| c.get());
        let mut v = Vec::new();
        for f in [0.15f32, 0.5, 0.85] {
            let y = y0 + ((y1 - y0) as f32 * f) as i32;
            let x = x0 + ((x1 - x0) as f32 * f) as i32;
            v.push((x0 - 3, y));
            v.push((x1 + 2, y));
            v.push((x, y1 + 2));
        }
        // the borders right at the corners (the reported bars at the corners)
        v.push((x0 - 3, y1 - 2));
        v.push((x1 + 2, y1 - 2));
        v.push((x0 + 2, y1 + 2));
        v.push((x1 - 3, y1 + 2));
        if r > 3 {
            v.push((x0 + 1, y0 + 1));
            v.push((x1 - 2, y0 + 1));
            v.push((x0 + 1, y1 - 2));
            v.push((x1 - 2, y1 - 2));
        }
        v
    }
}

fn sample(h: HWND) -> Vec<(i32, i32, u32)> {
    // Alt+Tab / minimize send the sheet (a no-activate tool window) behind the user's other windows: put it back right
    // under the viewer first, or the points read the user's desktop (the first visible run, 4 Dec, did exactly that)
    let sheet = HWND(SHEET_H.with(|c| c.get()) as _);
    unsafe {
        let _ = SetWindowPos(sheet, Some(h), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
    }
    std::thread::sleep(std::time::Duration::from_millis(150));
    points(h).into_iter().map(|(x, y)| (x, y, pixel(x, y))).collect()
}

/// Brings a window to the front and gives it the keyboard (the visible batch only).
fn front(h: HWND) -> bool {
    unsafe {
        use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
        let fg = GetForegroundWindow();
        let ft = GetWindowThreadProcessId(fg, None);
        let me = GetCurrentThreadId();
        if ft != me && ft != 0 {
            let _ = AttachThreadInput(me, ft, true);
        }
        let _ = BringWindowToTop(h);
        let _ = SetForegroundWindow(h);
        if ft != me && ft != 0 {
            let _ = AttachThreadInput(me, ft, false);
        }
        GetForegroundWindow() == h
    }
}

/// A picture of the window and 24 px round it (the green sheet; nothing else is there) as a BMP in --out: what the
/// user would see after Alt+Tab. Only the test window's own area is read, never the rest of the screen.
fn grab(h: HWND, name: &str) {
    let Some(out) = util::arg("--out") else { return };
    unsafe {
        let mut r = RECT::default();
        let _ = GetWindowRect(h, &mut r);
        let (x, y, w, ht) = (r.left - 24, r.top - 24, r.right - r.left + 48, r.bottom - r.top + 48);
        let sdc = GetDC(None);
        let mdc = CreateCompatibleDC(Some(sdc));
        let bmp = CreateCompatibleBitmap(sdc, w, ht);
        let old = SelectObject(mdc, bmp.into());
        let _ = BitBlt(mdc, 0, 0, w, ht, Some(sdc), x, y, SRCCOPY);
        let mut bi = BITMAPINFO::default();
        bi.bmiHeader = BITMAPINFOHEADER { biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32, biWidth: w, biHeight: -ht, biPlanes: 1, biBitCount: 32, biCompression: BI_RGB.0, ..Default::default() };
        let mut px = vec![0u8; (w * ht * 4) as usize];
        GetDIBits(mdc, bmp, 0, ht as u32, Some(px.as_mut_ptr() as _), &mut bi, DIB_RGB_COLORS);
        SelectObject(mdc, old);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mdc);
        ReleaseDC(None, sdc);
        let mut f = Vec::with_capacity(54 + px.len());
        let size = 54 + px.len() as u32;
        f.extend_from_slice(b"BM");
        f.extend_from_slice(&size.to_le_bytes());
        f.extend_from_slice(&0u32.to_le_bytes());
        f.extend_from_slice(&54u32.to_le_bytes());
        f.extend_from_slice(&40u32.to_le_bytes());
        f.extend_from_slice(&w.to_le_bytes());
        f.extend_from_slice(&(-ht).to_le_bytes());
        f.extend_from_slice(&1u16.to_le_bytes());
        f.extend_from_slice(&32u16.to_le_bytes());
        f.extend_from_slice(&[0u8; 24]);
        f.extend_from_slice(&px);
        let _ = std::fs::write(std::path::Path::new(&out).join(format!("{name}.bmp")), f);
    }
}

fn playing(v: &Viewer) -> &'static str {
    match v.t_player() {
        Some(p) if p.playing() => ", video playing",
        Some(_) => ", video PAUSED",
        None => "",
    }
}

fn alt_tab() {
    unsafe {
        let k = |vk: VIRTUAL_KEY, up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, time: 0, dwExtraInfo: 0 } },
        };
        let ins = [k(VK_MENU, false), k(VK_TAB, false), k(VK_TAB, true), k(VK_MENU, true)];
        SendInput(&ins, std::mem::size_of::<INPUT>() as i32);
    }
}

/// Alt+Tab the way a person does it: Alt held ~0.9 s so the task switcher shows, then let go. From a side thread, so
/// the window keeps answering and drawing meanwhile (as it does for the user).
fn alt_tab_slow() {
    std::thread::spawn(|| unsafe {
        let k = |vk: VIRTUAL_KEY, up: bool| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: vk, wScan: 0, dwFlags: if up { KEYEVENTF_KEYUP } else { KEYBD_EVENT_FLAGS(0) }, time: 0, dwExtraInfo: 0 } },
        };
        SendInput(&[k(VK_MENU, false)], std::mem::size_of::<INPUT>() as i32);
        std::thread::sleep(std::time::Duration::from_millis(80));
        SendInput(&[k(VK_TAB, false), k(VK_TAB, true)], std::mem::size_of::<INPUT>() as i32);
        std::thread::sleep(std::time::Duration::from_millis(900));
        SendInput(&[k(VK_MENU, true)], std::mem::size_of::<INPUT>() as i32);
    });
}

fn nudge(h: HWND) {
    unsafe {
        let mut r = RECT::default();
        let _ = GetWindowRect(h, &mut r);
        let _ = SetWindowPos(h, None, r.left + 1, r.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
        let _ = SetWindowPos(h, None, r.left, r.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

fn plain_window(class: PCWSTR, color: (u8, u8, u8), ex: WINDOW_EX_STYLE, style: WINDOW_STYLE, r: (i32, i32, i32, i32)) -> HWND {
    unsafe {
        let inst = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).unwrap_or_default();
        let wc = WNDCLASSW {
            lpfnWndProc: Some(plain_proc),
            hInstance: inst.into(),
            lpszClassName: class,
            hbrBackground: CreateSolidBrush(COLORREF(color.0 as u32 | (color.1 as u32) << 8 | (color.2 as u32) << 16)),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            ..Default::default()
        };
        RegisterClassW(&wc);
        CreateWindowExW(ex, class, w!("FastViewer test sheet"), style, r.0, r.1, r.2, r.3, None, None, Some(inst.into()), None).unwrap_or_default()
    }
}

/// Compares a sample with the baseline of the same active state, and in a rounded look with the sheet's green.
fn judge(st: &mut St, what: &str, now: &[(i32, i32, u32)], active: bool) {
    let rounded = crate::window::ROUND.with(|c| c.get()) > 0;
    let base = if active { &st.base_active } else { &st.base_inactive };
    let look = st.looks[st.li].clone();
    let mut wrong = Vec::new();
    for (i, &(x, y, c)) in now.iter().enumerate() {
        let b = base.get(i).map(|b| b.2).unwrap_or(c);
        let same = near(c, b, 14); // (the window shadow changes ~10 levels with the focus; bars are far brighter)
        let green = !rounded || near(c, sheet_rgb(), 10);
        if !same || !green {
            wrong.push(format!("({x},{y}) {c:06x} vs move {b:06x}"));
        }
    }
    st.checks += 1;
    if wrong.is_empty() {
        log(&format!("{look}{}: {what}: ok", if rounded { " (rounded)" } else { "" }));
    } else {
        st.bad += 1;
        log(&format!("{look}{}: {what}: FAILED: {} of {} points wrong: {}", if rounded { " (rounded)" } else { "" }, wrong.len(), now.len(), wrong.iter().take(6).cloned().collect::<Vec<_>>().join(", ")));
    }
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let h = HWND(v.t_hwnd() as _);
    let fg_ok = |what: &str, ok: bool| {
        if !ok {
            log(&format!("{what}: the window did not get the focus (Windows refused)"));
        }
    };
    if step == 1 {
        unsafe {
            let mut r = RECT::default();
            let _ = GetWindowRect(h, &mut r);
            let sheet = plain_window(w!("FV2TestSheet"), SHEET, WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW, WS_POPUP | WS_VISIBLE, (r.left - 120, r.top - 80, r.right - r.left + 240, r.bottom - r.top + 200));
            let _ = SetWindowPos(sheet, Some(h), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
            let other = plain_window(w!("FV2TestOther"), (90, 90, 90), WS_EX_TOOLWINDOW, WS_OVERLAPPEDWINDOW | WS_VISIBLE, (sw - 260, sh - 220, 220, 140));
            let mut looks: Vec<String> = crate::theme::LookId::ALL.iter().map(|l| l.id().to_string()).collect();
            if util::arg("--fvlook").is_none() && util::arg("--looks").is_none() {
                looks.retain(|l| l != "Custom");
            }
            if let Some(only) = util::arg("--looks") {
                looks.retain(|l| only.split(',').any(|o| o.eq_ignore_ascii_case(l)));
            }
            log(&format!("looks {looks:?}, corner fix {}, window round {} px", util::arg("--corner-fix").unwrap_or("3 (default)".into()), crate::window::ROUND.with(|c| c.get())));
            SHEET_H.with(|c| c.set(sheet.0 as isize));
            ST.with(|s| *s.borrow_mut() = St { sheet, other, looks, ..Default::default() });
            fg_ok("start", front(h));
        }
        return Some(0.8);
    }
    let done = ST.with(|s| {
        let s = s.borrow();
        s.li >= s.looks.len()
    });
    if done {
        ST.with(|s| {
            let s = s.borrow();
            log(&format!("{} of {} checks wrong", s.bad, s.checks));
            log(&format!("corners real: {}", if s.bad == 0 { "ok" } else { "FAILED" }));
            unsafe {
                let _ = DestroyWindow(s.sheet);
                let _ = DestroyWindow(s.other);
            }
        });
        util::log("test cornersreal end");
        c.acts.push(Act::Close);
        return Some(10.0);
    }
    let (sub, other, look) = ST.with(|s| {
        let s = s.borrow();
        (s.sub, s.other, s.looks[s.li].clone())
    });
    let next = |d: f64| {
        ST.with(|s| s.borrow_mut().sub += 1);
        Some(d)
    };
    match sub {
        0 => {
            v.t_set_look(c, &look);
            // a video plays (the user's bars were over a playing video): start it if it waits
            if v.t_player().map(|p| !p.playing()).unwrap_or(false) {
                v.t_toggle_play(c);
            }
            fg_ok("look", front(h));
            next(1.0)
        }
        1 => {
            nudge(h);
            next(0.7)
        }
        2 => {
            ST.with(|s| s.borrow_mut().base_active = sample(h));
            fg_ok("other", front(other));
            next(0.7)
        }
        3 => {
            let now = sample(h);
            nudge(h);
            ST.with(|s| s.borrow_mut().base_inactive = now);
            next(0.7)
        }
        4 => {
            let now = sample(h);
            ST.with(|s| {
                let mut s = s.borrow_mut();
                // the inactive baseline is the sample AFTER a move; the one before it is the deactivation's
                let before = std::mem::replace(&mut s.base_inactive, now.clone());
                judge(&mut s, "deactivated (another window took the focus)", &before, false);
            });
            fg_ok("activate", front(h));
            next(0.7)
        }
        5 => {
            ST.with(|s| judge(&mut s.borrow_mut(), "activated again (clicked back)", &sample(h), true));
            alt_tab();
            next(0.9)
        }
        6 => {
            let away = unsafe { GetForegroundWindow() } != h;
            if !away {
                log("Alt+Tab did not leave the window");
            }
            alt_tab();
            next(0.9)
        }
        7 => {
            let back = unsafe { GetForegroundWindow() } == h;
            let now = sample(h);
            grab(h, &format!("alttab-{}-fix{}", look.replace(' ', ""), util::arg("--corner-fix").unwrap_or("3".into())));
            let pl = playing(v);
            ST.with(|s| judge(&mut s.borrow_mut(), &format!("Alt+Tab away and back{}{pl}", if back { "" } else { " (NOT back: focus elsewhere)" }), &now, back));
            if !back {
                fg_ok("after alt-tab", front(h));
            }
            alt_tab_slow();
            ST.with(|s| s.borrow_mut().sub = 70);
            Some(1.8)
        }
        70 => {
            if unsafe { GetForegroundWindow() } == h {
                log("slow Alt+Tab did not leave the window");
            }
            alt_tab_slow();
            ST.with(|s| s.borrow_mut().sub = 71);
            Some(1.8)
        }
        71 => {
            let back = unsafe { GetForegroundWindow() } == h;
            let now = sample(h);
            grab(h, &format!("alttab-slow-{}-fix{}", look.replace(' ', ""), util::arg("--corner-fix").unwrap_or("3".into())));
            let pl = playing(v);
            ST.with(|s| judge(&mut s.borrow_mut(), &format!("slow Alt+Tab (switcher shown) away and back{}{pl}", if back { "" } else { " (NOT back: focus elsewhere)" }), &now, back));
            if !back {
                fg_ok("after slow alt-tab", front(h));
            }
            unsafe {
                let _ = ShowWindow(h, SW_MINIMIZE);
            }
            ST.with(|s| s.borrow_mut().sub = 8);
            Some(0.9)
        }
        8 => {
            util::log(&format!("test cornersreal: restore at {:.0} ms", crate::anim::clock() * 1000.0));
            unsafe {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            fg_ok("restore", front(h));
            ST.with(|s| s.borrow_mut().rs = 0);
            next(0.35)
        }
        9 if ST.with(|s| s.borrow().rs) < 3 => {
            // (sample takes 0.15 s: samples at ~0.5, 1.0, 1.5 s, the judged one at ~2.0 s)
            let now = sample(h);
            let green = now.iter().filter(|p| near(p.2, sheet_rgb(), 10)).count();
            log(&format!("after restore, at {:.0} ms: {green} of {} points green", crate::anim::clock() * 1000.0, now.len()));
            ST.with(|s| s.borrow_mut().rs += 1);
            Some(0.35)
        }
        9 => {
            let now = sample(h);
            grab(h, &format!("restore-{}-fix{}", look.replace(' ', ""), util::arg("--corner-fix").unwrap_or("3".into())));
            ST.with(|s| judge(&mut s.borrow_mut(), "minimized and restored", &now, true));
            // which remedy clears it (--restore-probe): the region again, the blur again, a 1 px move
            if util::arg("--restore-probe").is_some() {
                unsafe {
                    let _ = PostMessageW(Some(h), WM_APP + 22, WPARAM(0), LPARAM(0));
                }
                ST.with(|s| s.borrow_mut().sub = 80);
                return Some(0.8);
            }
            unsafe {
                let _ = ShowWindow(h, SW_MAXIMIZE);
            }
            next(0.9)
        }
        80 | 81 | 82 => {
            let what = ["probe: region set again", "probe: blur set again", "probe: 1 px move and back"][(sub - 80) as usize];
            let now = sample(h);
            grab(h, &format!("probe{}-{}", sub - 79, look.replace(' ', "")));
            ST.with(|s| judge(&mut s.borrow_mut(), what, &now, true));
            match sub {
                80 => {
                    crate::window::set_see_through(h, false, false);
                    crate::window::set_see_through(h, true, true);
                }
                81 => nudge(h),
                _ => unsafe {
                    let _ = ShowWindow(h, SW_MAXIMIZE);
                },
            }
            ST.with(|s| s.borrow_mut().sub = if sub == 82 { 10 } else { sub + 1 });
            Some(0.9)
        }
        10 => {
            unsafe {
                let _ = ShowWindow(h, SW_RESTORE);
            }
            fg_ok("unmaximize", front(h));
            next(0.9)
        }
        _ => {
            ST.with(|s| {
                let mut s = s.borrow_mut();
                judge(&mut s, "maximized and restored", &sample(h), true);
                s.li += 1;
                s.sub = 0;
            });
            Some(0.3)
        }
    }
}
