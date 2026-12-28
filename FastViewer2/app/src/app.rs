// One FastViewer process for every window.
//
// - Each window runs on its own UI thread (its own message loop, UI tree and text caches); all windows share the
//   render thread (one graphics device: one D3D/D2D device, one DirectComposition device, one picture table), the
//   decode pool, DirectWrite and the embedded Inter font.
// - A second FastViewer started by File Explorer hands its file to the running one through a private pipe and quits
//   (the file opens in a new window of the running process in a few ms, no new process start-up).
// - "Stay ready in the background": when the last window closes, the process stays with an icon by the clock and
//   keeps the pipe open (double-click the icon: a new window; right-click: Quit).
use crate::gfx::Gfx;
use crate::util;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{
    Mutex, OnceLock,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use windows::Win32::{
    Foundation::*,
    Storage::FileSystem::*,
    System::{Com::*, Pipes::*, RemoteDesktop::ProcessIdToSessionId, Threading::*},
    UI::{HiDpi::*, Shell::*, WindowsAndMessaging::*},
};
use windows::core::*;

pub const WM_APP_OPEN: u32 = WM_APP + 9;
const WM_APP_TRAY: u32 = WM_APP + 10;
const WM_APP_WINDOWS: u32 = WM_APP + 11;

static GFX: OnceLock<Gfx> = OnceLock::new();
static OPEN_WINDOWS: AtomicUsize = AtomicUsize::new(0);
static OPENS: Mutex<Option<HashMap<isize, PathBuf>>> = Mutex::new(None);
static MAIN_THREAD: AtomicUsize = AtomicUsize::new(0);
static FIRST_SHOWN: AtomicBool = AtomicBool::new(false);
pub static TEST: OnceLock<Option<String>> = OnceLock::new();

pub fn gfx() -> Gfx {
    GFX.get().expect("render thread").clone()
}

/// The first picture of the process is on its way to the screen (start-up marks).
pub fn photo_shown() {
    if !FIRST_SHOWN.swap(true, Ordering::Relaxed) {
        util::mark("photo_shown");
    }
}

/// Hands a path to a window (from a dialog run outside its UI borrow, or the pipe).
pub fn post_open(hwnd: HWND, p: &Path) {
    OPENS.lock().unwrap().get_or_insert_with(HashMap::new).insert(hwnd.0 as isize, p.to_path_buf());
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_APP_OPEN, WPARAM(0), LPARAM(0));
    }
}

pub const WM_APP_NOTE: u32 = WM_APP + 13;
static NOTES: std::sync::Mutex<Vec<(isize, String, bool)>> = std::sync::Mutex::new(Vec::new());

/// A short note for a window's toast from outside its UI borrow (a dialog's result); `failed` picks the info icon
/// instead of the tick (was told by the English words "Couldn't", which other languages don't start with).
pub fn post_note(hwnd: HWND, text: &str, failed: bool) {
    NOTES.lock().unwrap().push((hwnd.0 as isize, text.to_string(), failed));
    unsafe {
        let _ = PostMessageW(Some(hwnd), WM_APP_NOTE, WPARAM(0), LPARAM(0));
    }
}

pub fn take_notes(hwnd: HWND) -> Vec<(String, bool)> {
    let mut g = NOTES.lock().unwrap();
    let (mine, rest): (Vec<_>, Vec<_>) = g.drain(..).partition(|(h, _, _)| *h == hwnd.0 as isize);
    *g = rest;
    mine.into_iter().map(|(_, t, f)| (t, f)).collect()
}

pub fn take_open(hwnd: HWND) -> Option<PathBuf> {
    OPENS.lock().unwrap().as_mut().and_then(|m| m.remove(&(hwnd.0 as isize)))
}

fn pipe_name() -> HSTRING {
    let mut sid = 0u32;
    unsafe {
        let _ = ProcessIdToSessionId(GetCurrentProcessId(), &mut sid);
    }
    HSTRING::from(pipe_name_for(&crate::system::exe(), sid))
}

/// One pipe per exe name (READINESS B6a): the betas (FastViewer2.exe) keep the name they always had, so a beta still
/// hands files to an older beta; any other exe (the released FastViewer.exe) gets its own, so a beta that is still
/// running never takes the files meant for FastViewer.exe, or the first start after 1.33's update.
/// `--pipe-old`: one name for all (the test's control).
fn pipe_name_for(exe: &Path, sid: u32) -> String {
    let stem = exe.file_stem().map(|s| s.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if stem == "fastviewer2" || util::flag("--pipe-old") {
        format!(r"\\.\pipe\FastViewer2-{sid}")
    } else {
        format!(r"\\.\pipe\FastViewer2-{stem}-{sid}")
    }
}

/// Gives the file to a FastViewer that is already running. True = it took it (this process can quit).
pub fn hand_over(path: Option<&Path>) -> bool {
    unsafe {
        let name = pipe_name();
        let Ok(h) = CreateFileW(&name, FILE_GENERIC_WRITE.0, FILE_SHARE_NONE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) else { return false };
        // this process was started by File Explorer and may bring a window to the front; it hands that right to the
        // running FastViewer, whose new window then comes to the front (1.x; until 1 Dec 2026 it could open behind)
        let mut pid = 0u32;
        if GetNamedPipeServerProcessId(h, &mut pid).is_ok() && pid != 0 {
            let _ = AllowSetForegroundWindow(pid);
        }
        let msg = format!("open\t{}\n", path.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default());
        let mut n = 0;
        let ok = WriteFile(h, Some(msg.as_bytes()), Some(&mut n), None).is_ok();
        let _ = CloseHandle(h);
        ok
    }
}

/// "A FastViewer is starting or running" (one name per pipe): held from the start until the end begins.
static HERE: Mutex<isize> = Mutex::new(0);

/// `hand_over`, also when the other FastViewer is still starting: several photos opened at once from File Explorer start one
/// FastViewer each, at the same moment, and none found the other's pipe yet: several stayed, each with its icon
/// (second code review, G3). A first start doesn't wait.
pub fn hand_over_or_first(path: Option<&Path>) -> bool {
    if hand_over(path) {
        return true;
    }
    unsafe {
        let name = pipe_name().to_string_lossy().replace(r"\\.\pipe\", "Local\\") + "-here";
        let Ok(h) = windows::Win32::System::Threading::CreateMutexW(None, false, &HSTRING::from(name)) else { return false };
        let other = GetLastError() == ERROR_ALREADY_EXISTS;
        *HERE.lock().unwrap() = h.0 as isize;
        let t0 = std::time::Instant::now();
        while other && t0.elapsed().as_millis() < 1500 {
            std::thread::sleep(std::time::Duration::from_millis(15));
            if hand_over(path) {
                return true;
            }
        }
    }
    false
}

/// This process is ending (no window left, "stay ready" off): files are taken no more. Held while a window is opened
/// for a file handed over, so one of the two always wins.
static ENDING: Mutex<bool> = Mutex::new(false);
static PIPE_GONE: AtomicBool = AtomicBool::new(false);

/// The end: the pipe goes first, so a file double-clicked now starts a FastViewer of its own (it was handed to this
/// one, which was tidying up, and never opened; code review, 21 Dec 2026).
fn pipe_end() {
    *ENDING.lock().unwrap() = true;
    // (a FastViewer started now doesn't wait for this one)
    let h = std::mem::take(&mut *HERE.lock().unwrap());
    if h != 0 {
        unsafe {
            let _ = CloseHandle(HANDLE(h as _));
        }
    }
    // (a word through the pipe wakes its thread)
    unsafe {
        if let Ok(h) = CreateFileW(&pipe_name(), FILE_GENERIC_WRITE.0, FILE_SHARE_NONE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) {
            let _ = WriteFile(h, Some(b"end\n"), None, None);
            let _ = CloseHandle(h);
        }
    }
    let t0 = std::time::Instant::now();
    while !PIPE_GONE.load(Ordering::Acquire) && t0.elapsed().as_millis() < 300 {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
}

/// A file handed over in the very moment this process began to end: a new FastViewer opens it.
fn open_in_new(p: &str) {
    if util::flag("--pipe") {
        util::log("pipe: closing: a new FastViewer would open the file (a test)");
        return;
    }
    let Ok(exe) = std::env::current_exe() else { return };
    let mut c = std::process::Command::new(exe);
    c.arg("--new-process");
    if !p.is_empty() {
        c.arg(p);
    }
    match c.spawn() {
        Ok(k) => unsafe {
            let _ = AllowSetForegroundWindow(k.id());
            util::log("pipe: closing: a new FastViewer opens the file");
        },
        Err(e) => util::log(&format!("pipe: closing, and no new FastViewer: {e}")),
    }
}

fn pipe_server() {
    let name = pipe_name();
    loop {
        if *ENDING.lock().unwrap() {
            PIPE_GONE.store(true, Ordering::Release);
            return;
        }
        unsafe {
            let h = CreateNamedPipeW(&name, PIPE_ACCESS_INBOUND, PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS, PIPE_UNLIMITED_INSTANCES, 0, 4096, 0, None);
            if h.is_invalid() {
                util::log("pipe: could not create");
                return;
            }
            let ok = ConnectNamedPipe(h, None).is_ok() || GetLastError() == ERROR_PIPE_CONNECTED;
            if ok {
                let mut buf = vec![0u8; 4096];
                let mut got = Vec::new();
                loop {
                    let mut n = 0;
                    if ReadFile(h, Some(&mut buf), Some(&mut n), None).is_err() || n == 0 {
                        break;
                    }
                    got.extend_from_slice(&buf[..n as usize]);
                    if got.ends_with(b"\n") {
                        break;
                    }
                }
                let s = String::from_utf8_lossy(&got).trim_end().to_string();
                if let Some(p) = s.strip_prefix("open\t") {
                    util::log(&format!("pipe: open {p} at {:.1} ms (process clock)", util::since_start_ms()));
                    // (handed over: the new window comes to the front, never behind File Explorer)
                    let ending = ENDING.lock().unwrap();
                    if *ending {
                        drop(ending);
                        open_in_new(p);
                    } else {
                        open_window(if p.is_empty() { None } else { Some(PathBuf::from(p)) }, Some(WinOpts { front: true, hidden: util::flag("--hidden"), ..Default::default() }));
                    }
                }
            }
            let _ = DisconnectNamedPipe(h);
            let _ = CloseHandle(h);
        }
    }
}

/// Where a new window goes and how it looks (tests set these; otherwise from the settings).
#[derive(Clone, Default)]
pub struct WinOpts {
    pub rect: Option<(i32, i32, i32, i32)>,
    pub hidden: bool,
    /// Handed over by another FastViewer (a file double-clicked in File Explorer): the window comes to the front.
    pub front: bool,
}

/// Quit from the tray: every window closes and the process ends (it does not stay ready).
static QUITTING: AtomicBool = AtomicBool::new(false);
/// The open windows (Quit closes them).
static HWNDS: Mutex<Vec<isize>> = Mutex::new(Vec::new());

/// What the tray icon's double-click (and "Open FastViewer") opens: the last file or folder opened, if it is still
/// there; else the welcome screen. (1.x: "double-click reopens the last file"; until 1 Dec 2026 always the welcome.)
pub fn tray_target() -> Option<PathBuf> {
    // (network folders that are switched off: at most 0.6 s for all of them)
    let until = std::time::Instant::now() + std::time::Duration::from_millis(600);
    crate::files::recent().into_iter().map(PathBuf::from).find(|p| crate::files::there_within(p, until.saturating_duration_since(std::time::Instant::now()).as_millis() as u64))
}

/// The tray icon is shown only while no window is open (1.x: "the icon goes when a window opens").
pub fn tray_wanted(windows: usize, keep_ready: bool, quitting: bool) -> bool {
    windows == 0 && keep_ready && !quitting
}

/// Opens a window on its own UI thread.
pub fn open_window(path: Option<PathBuf>, opts: Option<WinOpts>) {
    let n = OPEN_WINDOWS.fetch_add(1, Ordering::SeqCst) + 1;
    // (the main loop takes the tray icon away: a window is open)
    let t = MAIN_THREAD.load(Ordering::Relaxed);
    if t != 0 {
        unsafe {
            let _ = PostThreadMessageW(t as u32, WM_APP_WINDOWS, WPARAM(n), LPARAM(0));
        }
    }
    let r = std::thread::Builder::new().name("window".into()).spawn(move || {
        window_main(path, opts.unwrap_or_default());
        let left = OPEN_WINDOWS.fetch_sub(1, Ordering::SeqCst) - 1;
        let t = MAIN_THREAD.load(Ordering::Relaxed);
        unsafe {
            let _ = PostThreadMessageW(t as u32, WM_APP_WINDOWS, WPARAM(left), LPARAM(0));
        }
    });
    if r.is_err() {
        OPEN_WINDOWS.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Every window closes (their usual closing saves) and the process ends: the tray's Quit, and an update or "Go back"
/// once the other version is up. Any thread.
pub fn quit_all() {
    QUITTING.store(true, Ordering::SeqCst);
    let hs: Vec<isize> = HWNDS.lock().unwrap().clone();
    unsafe {
        for h in hs {
            let _ = PostMessageW(Some(HWND(h as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        if window_count() == 0 {
            let t = MAIN_THREAD.load(Ordering::Relaxed);
            let _ = PostThreadMessageW(t as u32, WM_QUIT, WPARAM(0), LPARAM(0));
        }
    }
}

/// Every window open now, the oldest first.
pub fn windows_open() -> Vec<isize> {
    HWNDS.lock().unwrap().clone()
}

pub fn quitting() -> bool {
    QUITTING.load(Ordering::SeqCst)
}

pub fn window_count() -> usize {
    OPEN_WINDOWS.load(Ordering::SeqCst)
}

fn window_main(path: Option<PathBuf>, o: WinOpts) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let gfx = gfx();
    let pacer = crate::gfx::Pacer::start();
    let (s, st) = crate::settings::load_start();
    set_language(&s);
    // the health log follows Settings > About > Keep a health log from the first window on (it starts off until here)
    crate::health_hooks::set_enabled(s.health_log);
    crate::tracks::set_gains(&s.sound_vol);
    let th = crate::looks::from_settings(&s);
    let dark = th.dark;
    let text = match crate::text::TextSys::new() {
        Ok(t) => t,
        Err(e) => {
            util::log(&format!("DirectWrite failed: {e:?}"));
            return;
        }
    };
    let hidden = o.hidden;
    let num = |n: &str| util::arg(n).and_then(|s| s.parse::<i32>().ok());
    // place: test options, else the remembered bounds (DIPs), else the default; each further window steps 30 px
    let k = (window_count() as i32 - 1).max(0) * 30;
    let mut scale = None;
    let (x, y, w, h) = match (o.rect, s.bounds) {
        (Some(r), _) => r,
        (None, _) if num("--w").is_some() => (num("--x").unwrap_or(160), num("--y").unwrap_or(120), num("--w").unwrap_or(1100), num("--h").unwrap_or(700)),
        (None, Some(b)) => {
            let exact = s.line("boundsAt").and_then(|l| crate::screens::exact(&crate::screens::all(), l, &crate::viewer::place_key(b)));
            let (x, y, w, h, k1) = crate::window::place_from_bounds(b, exact);
            scale = Some(k1);
            (x + k, y + k, w, h)
        }
        _ => (160 + k, 120 + k, 1100, 700),
    };
    let opts = crate::window::Options { x, y, w, h, scale, hidden, open_fade: s.open_fade };
    let hwnd = match crate::window::create(&opts, dark) {
        Ok(h) => h,
        Err(e) => {
            util::log(&format!("window failed: {e:?}"));
            return;
        }
    };
    crate::window::set_see_through(hwnd, th.window.a < 0.999, th.blur_behind);
    util::mark("window");
    gfx.send(crate::gfx::Msg::Init(hwnd.0 as isize));
    let mut ui = crate::ui::Ui::new(th, text);
    HWNDS.lock().unwrap().push(hwnd.0 as isize);
    if quitting() {
        // (made while everything closes: `quit_all` didn't see it)
        unsafe {
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
    }
    if o.front && !hidden {
        FRONT.with(|f| f.set(hwnd.0 as isize));
    }
    let pinned = s.pinned;
    let maxed = s.maximized && o.rect.is_none() && !hidden;
    let mut v = crate::viewer::Viewer::new(&mut ui, hwnd, s, st);
    if let Some(t) = TEST.get().cloned().flatten() {
        v.test = Some(crate::vtest::VTest::new(&t));
    }
    ui.layout();
    let mut win = crate::window::new_win(hwnd, ui, gfx, pacer, Box::new(v));
    // the first file: its decode starts before the window's first frame
    win.with_app(|a, c| {
        let v = a.as_viewer().unwrap();
        match &path {
            Some(p) => v.open(c, p),
            None => v.open_none(c),
        }
        if pinned {
            c.acts.push(crate::window::Act::Topmost(true));
        }
        if maxed {
            c.acts.push(crate::window::Act::MaxRestore);
        }
    });
    util::mark("ui_built");
    crate::window::run(win, hidden);
    HWNDS.lock().unwrap().retain(|h| *h != hwnd.0 as isize);
}

thread_local! {
    /// This thread's window was handed over: it comes to the front when it is first shown (window.rs `run`).
    pub static FRONT: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

/// The process: the render thread, the first window, the pipe; then waits until no window is left.
pub fn run(path: Option<PathBuf>, test: Option<String>) {
    let _ = TEST.set(test.clone());
    MAIN_THREAD.store(unsafe { windows::Win32::System::Threading::GetCurrentThreadId() } as usize, Ordering::Relaxed);
    let _ = GFX.set(Gfx::start());
    // test windows are cloaked, unless --show (the visible batch grabs them from the real screen)
    let hidden = (test.is_some() && !util::flag("--show")) || util::flag("--hidden");
    let n = util::arg("--windows").and_then(|s| s.parse::<usize>().ok()).unwrap_or(1).max(1);
    for i in 0..n {
        let r = if n > 1 { Some((40 + (i as i32 % 10) * 40, 40 + (i as i32 / 10) * 40 + (i as i32 % 10) * 10, 900, 600)) } else { None };
        open_window(path.clone(), Some(WinOpts { rect: r, hidden, front: false }));
    }
    // (`--pipe`: a test of the hand-over, only with an exe of another name: the name is the pipe's)
    let pipe = test.is_none() || util::flag("--pipe");
    if pipe {
        let _ = std::thread::Builder::new().name("pipe".into()).spawn(pipe_server);
    }
    if test.is_some() {
        // (a test runs no pipe; the name it would have, for tests\release\pipes.ps1)
        util::log(&format!("pipe name: {}", pipe_name()));
    }
    let mut tray: Option<HWND> = None;
    let mut msg = MSG::default();
    unsafe {
        // the thread message queue exists from here (window threads post WM_APP_WINDOWS to it)
        let _ = PeekMessageW(&mut msg, None, 0, 0, PM_NOREMOVE);
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            if msg.hwnd.is_invalid() && msg.message == WM_APP_WINDOWS {
                if msg.wParam.0 == 0 && window_count() == 0 {
                    let (s, _) = crate::settings::load();
                    if tray_wanted(0, s.keep_ready, QUITTING.load(Ordering::SeqCst)) && test.is_none() && !util::flag("--no-background") {
                        // stay ready: drop what the windows used, show the icon by the clock
                        if tray.is_none() {
                            tray = tray_icon();
                        }
                        if !s.background_told {
                            // once: say where FastViewer went (like 1.x)
                            if let Some(t) = tray {
                                tray_notice(t, fvlang::t("tray.stillReady"), fvlang::t("tray.stillReadyBody"));
                            }
                            let mut s2 = s.clone();
                            s2.background_told = true;
                            crate::settings::save(&s2);
                            util::log("background: one-time notice shown");
                        }
                        // nothing on screen: give the memory back to Windows (it comes back as pages are touched)
                        let _ = windows::Win32::System::ProcessStatus::K32EmptyWorkingSet(windows::Win32::System::Threading::GetCurrentProcess());
                        util::log("background: no window left, staying ready");
                        continue;
                    }
                    util::log("app: no window left: ending");
                    if pipe && !util::flag("--pipe-end-old") {
                        // (a file handed over a moment ago: its window counts already, and this isn't the end)
                        let mut e = ENDING.lock().unwrap();
                        if window_count() > 0 {
                            continue;
                        }
                        *e = true;
                    }
                    break;
                }
                // a window is open: the icon goes (until 1 Dec 2026 it stayed: `take` dropped it without removing it)
                if window_count() > 0 {
                    if let Some(t) = tray.take() {
                        tray_remove(t);
                    }
                }
                continue;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
            if msg.message == WM_QUIT {
                break;
            }
        }
    }
    if let Some(t) = tray {
        tray_remove(t);
    }
    if pipe && !util::flag("--pipe-end-old") {
        pipe_end();
    }
    gfx().quit();
}

extern "system" fn tray_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        if msg == WM_ENDSESSION && wp.0 != 0 {
            crate::crashguard::clean_end();
        }
        // Explorer started again: it forgot every icon by the clock, and without ours nothing could quit FastViewer (second code
        // review, G6)
        static AGAIN: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
        if msg != 0 && msg == *AGAIN.get_or_init(|| RegisterWindowMessageW(w!("TaskbarCreated"))) {
            tray_add(hwnd);
            return LRESULT(0);
        }
        if msg == WM_APP_TRAY {
            match lp.0 as u32 {
                WM_LBUTTONDBLCLK => open_window(tray_target(), Some(WinOpts { front: true, ..Default::default() })),
                WM_RBUTTONUP | WM_CONTEXTMENU => {
                    let m = CreatePopupMenu().unwrap_or_default();
                    let _ = AppendMenuW(m, MF_STRING, 1, &windows::core::HSTRING::from(fvlang::t("tray.open")));
                    let _ = AppendMenuW(m, MF_STRING, 2, &windows::core::HSTRING::from(fvlang::t("tray.quit")));
                    let mut p = POINT::default();
                    let _ = GetCursorPos(&mut p);
                    let _ = SetForegroundWindow(hwnd);
                    let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, Some(0), hwnd, None);
                    let _ = DestroyMenu(m);
                    match cmd.0 {
                        1 => open_window(tray_target(), Some(WinOpts { front: true, ..Default::default() })),
                        // Quit quits (1.x): every window closes and the process ends
                        2 => {
                            QUITTING.store(true, Ordering::SeqCst);
                            for h in HWNDS.lock().unwrap().iter() {
                                let _ = PostMessageW(Some(HWND(*h as _)), WM_CLOSE, WPARAM(0), LPARAM(0));
                            }
                            if window_count() == 0 {
                                PostQuitMessage(0);
                            }
                        }
                        _ => {}
                    }
                }
                _ => {}
            }
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}

fn tray_icon() -> Option<HWND> {
    unsafe {
        let inst = windows::Win32::System::LibraryLoader::GetModuleHandleW(None).ok()?;
        let wc = WNDCLASSW { lpfnWndProc: Some(tray_proc), hInstance: inst.into(), lpszClassName: w!("FastViewer2Tray"), ..Default::default() };
        RegisterClassW(&wc);
        // a hidden top-level window (never shown), not a message-only one: only top-level windows hear WM_ENDSESSION,
        // which the crash guard needs while FastViewer waits in the tray with no window open (B4)
        let hwnd = CreateWindowExW(WINDOW_EX_STYLE(0), w!("FastViewer2Tray"), w!("FastViewer"), WINDOW_STYLE(0), 0, 0, 0, 0, None, None, Some(inst.into()), None).ok()?;
        tray_add(hwnd);
        Some(hwnd)
    }
}

fn tray_add(hwnd: HWND) {
    unsafe {
        let Ok(inst) = windows::Win32::System::LibraryLoader::GetModuleHandleW(None) else { return };
        let mut nid = NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1, uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP, uCallbackMessage: WM_APP_TRAY, ..Default::default() };
        nid.hIcon = LoadIconW(Some(inst.into()), PCWSTR(1 as _)).unwrap_or_else(|_| LoadIconW(None, IDI_APPLICATION).unwrap_or_default());
        let tip: Vec<u16> = fvlang::t("tray.ready").encode_utf16().collect();
        nid.szTip[..tip.len().min(127)].copy_from_slice(&tip[..tip.len().min(127)]);
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
    }
}

fn tray_remove(hwnd: HWND) {
    unsafe {
        let nid = NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1, ..Default::default() };
        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
        let _ = DestroyWindow(hwnd);
    }
}

/// A balloon from the tray icon (Windows shows it as a notification).
fn tray_notice(hwnd: HWND, title: &str, text: &str) {
    unsafe {
        let mut nid = NOTIFYICONDATAW { cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32, hWnd: hwnd, uID: 1, uFlags: NIF_INFO, dwInfoFlags: NIIF_INFO, ..Default::default() };
        let t: Vec<u16> = title.encode_utf16().take(63).collect();
        nid.szInfoTitle[..t.len()].copy_from_slice(&t);
        let b: Vec<u16> = text.encode_utf16().take(255).collect();
        nid.szInfo[..b.len()].copy_from_slice(&b);
        let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
    }
}

/// The language in use, from settings (4d). Hidden test runs stay English (their checks read English words) unless
/// `--lang en|nl|ru` asks for another.
pub fn set_language(s: &crate::settings::Settings) {
    let choice = match util::arg("--lang") {
        Some(l) => fvlang::Choice::parse(&l),
        None if util::arg("--test").is_some() => fvlang::Choice::parse("en"),
        None => fvlang::Choice::parse(&s.language),
    };
    let l = fvlang::set(choice);
    util::log(&format!("language: {} ({})", l.code(), choice.value()));
}
