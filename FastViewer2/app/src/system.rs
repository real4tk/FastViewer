// FastViewer2-system connected (phase 4d): the updater, the error log and report, the default app, going back to 1.x.
// The library's calls block (network, registry, files), so they run on worker threads here; the window that asked
// hears about a change through WM_APP_SYSTEM and reads `state()` (viewer_system.rs shows it).
//
// Test runs never reach GitHub (a check needs `--update-port <port>`: a local stand-in, 127.0.0.1 only), never write
// the user's error log (`--errors <file>`, else a scratch file in %TEMP%) and never touch the registry by themselves.
use crate::util;
use fvsystem::{assoc, report, update};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};

/// Cargo.toml's version; a test build may say another (`FV_VERSION=2.0.0`, the beta take-over test's fake release).
pub const VERSION: &str = match option_env!("FV_VERSION") {
    Some(v) => v,
    None => env!("CARGO_PKG_VERSION"),
};
pub const WM_APP_SYSTEM: u32 = WM_APP + 60;

static ARRIVAL: Mutex<Option<update::Arrival>> = Mutex::new(None);
static ARRIVED: AtomicBool = AtomicBool::new(false);
static STARTED: AtomicBool = AtomicBool::new(false);

/// main(), before anything else: true = this run was the updater's self-check (quit at once: no window, no pipe).
pub fn early() -> bool {
    if update::answer_selfcheck(VERSION) {
        return true;
    }
    error_log().install_handlers();
    if !testing() {
        // a mistake inside FastViewer stops the program at once (release builds abort): say so instead of vanishing
        // without a word (audit item 1). After the error log's own hook (the report is written first); the message
        // shows from a thread of its own so no window of ours runs while its state is half changed.
        let prev = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            prev(info);
            let _ = std::thread::spawn(|| unsafe {
                use windows::Win32::UI::WindowsAndMessaging::*;
                let _ = MessageBoxW(None, &windows::core::HSTRING::from(format!("{}\n\n{}", fvlang::t("sys.crashed"), fvlang::t("sys.crashedAfter"))), &windows::core::HSTRING::from("FastViewer"), MB_OK | MB_ICONERROR | MB_SETFOREGROUND);
            })
            .join();
        }));
    }
    let a = update::arrival();
    ARRIVED.store(a.is_some(), Ordering::Relaxed);
    *ARRIVAL.lock().unwrap() = a;
    false
}

/// Windows' media features (Media Foundation) are there (READINESS S13). Windows N without the Media Feature Pack has
/// none: FastViewer can't work, and says so instead of Windows' "mfplat.dll was not found" (the two DLLs are
/// delay-loaded: build.rs). Started by an updater (1.33 or 2.0), this process ends at once with exit code 78 so the
/// updater puts the old version back, and a copy of it started without the update's words tells the user.
/// Tests: `--pretend-no-media`, and the message is logged instead of shown; `--no-media-old` skips the check.
/// Called after the hand-over (review 19 Dec): a double-click that only passes its file on never loads the DLLs.
pub fn media_check() -> bool {
    if util::flag("--no-media-old") {
        return true;
    }
    let there = !(testing() && util::flag("--pretend-no-media"))
        && ["mfplat.dll", "mfreadwrite.dll"].iter().all(|d| unsafe {
            use windows::Win32::System::LibraryLoader::{LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW};
            LoadLibraryExW(&windows::core::HSTRING::from(*d), None, LOAD_LIBRARY_SEARCH_SYSTEM32).is_ok()
        });
    if there {
        return true;
    }
    let by_updater = util::arg(update::UPDATED_FLAG).is_some();
    if by_updater {
        if !testing() {
            let _ = std::process::Command::new(exe()).arg("--tell-no-media").spawn();
        } else {
            util::log("no media features: started by an updater: exit 78 at once (a copy tells the user)");
        }
        std::process::exit(78);
    }
    let text = fvlang::t("sys.noMedia");
    if testing() {
        util::log(&format!("no media features: told: {text}"));
    } else {
        unsafe {
            use windows::Win32::UI::WindowsAndMessaging::*;
            let _ = MessageBoxW(None, &windows::core::HSTRING::from(text), &windows::core::HSTRING::from("FastViewer"), MB_OK | MB_ICONERROR | MB_SETFOREGROUND);
        }
    }
    std::process::exit(78);
}

/// Started by an update (or by 1.33 handing over): this process opens its own window, never hands over to the old one.
pub fn arrived() -> bool {
    ARRIVED.load(Ordering::Relaxed)
}

/// A test run (or the phase 1a demo): no GitHub, no registry, no user files.
fn testing() -> bool {
    util::arg("--test").is_some() || util::flag("--demo")
}

/// %LOCALAPPDATA%\FastViewer2\errors.txt; a test run writes `--errors <file>` or a scratch file, never the user's.
pub fn error_log() -> report::ErrorLog {
    if let Some(f) = util::arg("--errors") {
        return report::ErrorLog::at(PathBuf::from(f), VERSION);
    }
    if testing() {
        return report::ErrorLog::at(std::env::temp_dir().join("FastViewer2-test-errors.txt"), VERSION);
    }
    report::ErrorLog::new(VERSION)
}

/// A handled error worth reporting (1.x's "kept running"): into the error log, at most 30 a minute.
pub fn kept_running(text: &str) {
    util::log(&format!("error (kept running): {text}"));
    error_log().kept_running(text);
    fvhealth::error();
}

pub fn exe() -> PathBuf {
    std::env::current_exe().unwrap_or_default()
}

pub fn identity() -> assoc::Identity {
    assoc::Identity::for_exe(&exe())
}

/// Another window opened in this process ("Stay ready" keeps it for days): an offer nobody can see any more shows here, and
/// the daily check is asked for again (it ran once per process: second code review, A4).
fn later_window(owner: isize) {
    let gone = |h: isize| h == 0 || !unsafe { windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(HWND(h as _))) }.as_bool();
    let offer = with(|s| {
        let show = matches!(s.up, Up::Offer(_)) && gone(s.owner);
        if show {
            s.owner = owner;
        }
        show
    });
    if offer {
        post(owner, 0);
        return;
    }
    if !can_check() || busy() {
        return;
    }
    let _ = std::thread::Builder::new().name("update wait".into()).spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(if testing() { 1 } else { 3 }));
        if !busy() && !matches!(state().1, Up::Offer(_)) && due(&crate::settings::load().0) {
            check(owner, false);
        }
    });
}

/// Windows with a job running (a save, captions, a download of an add-on): an update or Go back closes every window, so it
/// waits for all of them (a job in another window was stopped without a word: second code review, A3).
static JOBS: Mutex<Vec<isize>> = Mutex::new(Vec::new());
pub fn job_note(hwnd: isize, on: bool) {
    let mut j = JOBS.lock().unwrap();
    j.retain(|h| *h != hwnd);
    if on {
        j.push(hwnd);
    }
}
pub fn jobs_running() -> bool {
    !JOBS.lock().unwrap().is_empty()
}

/// The first window is on screen (window.rs, once per process): the updater's "I am up", then the upkeep.
pub fn first_window_shown(owner: isize) {
    if STARTED.swap(true, Ordering::SeqCst) {
        later_window(owner);
        return;
    }
    check_closed_last_time(owner);
    // phase 5: a 2.0 beta's settings that differ from 1.x's: the first-start card (viewer_beta.rs), a moment after
    // the window is up (the store was opened by the window's own settings read)
    if !util::flag("--no-beta-card") {
        let _ = std::thread::Builder::new().name("beta card".into()).spawn(move || {
            if !crate::settings::beta_choices().is_empty() {
                std::thread::sleep(std::time::Duration::from_millis(400));
                post(owner, 9);
            }
        });
    }
    // 1.x: 3 s after the start, when autoUpdate is on and the last check is 20 hours old
    if due(&crate::settings::load().0) {
        let _ = std::thread::Builder::new().name("update wait".into()).spawn(move || {
            std::thread::sleep(std::time::Duration::from_secs(if testing() { 1 } else { 3 }));
            check(owner, false);
        });
    }
    let arrival = ARRIVAL.lock().unwrap().take();
    if let Some(a) = arrival {
        let told = a.ready();
        util::log(&format!("update: started by an update (old file {:?}); told the old version: {told}", a.old_exe));
        let h = a.finish(exe(), std::env::temp_dir());
        let beta = util::arg("--remove-beta").map(PathBuf::from);
        let _ = std::thread::Builder::new().name("update finish".into()).spawn(move || {
            for l in h.join().unwrap_or_default() {
                util::log(&format!("update: {l}"));
            }
            // (after the old process closed: finish() waited for it)
            if let Some(b) = beta {
                for l in remove_beta(&b) {
                    util::log(&format!("update: {l}"));
                }
                // (20 Dec 2026: a beta copy still in use after those 10 s, a second beta window left open, stayed
                // for good. It is noted and tried again at every start until it is gone.)
                if b.exists() {
                    let _ = std::fs::write(beta_left_file(), b.to_string_lossy().as_bytes());
                    util::log(&format!("update: beta: {} noted, to be removed at a later start", b.display()));
                }
            }
        });
    } else if beta_left_file().is_file() && !util::flag("--beta-left-old") {
        let _ = std::thread::Builder::new().name("beta left".into()).spawn(|| {
            let note = beta_left_file();
            let b = PathBuf::from(std::fs::read_to_string(&note).unwrap_or_default().trim());
            if b.as_os_str().is_empty() || !b.exists() {
                let _ = std::fs::remove_file(&note);
                return;
            }
            for l in remove_beta(&b) {
                util::log(&format!("update: {l}"));
            }
            if !b.exists() {
                let _ = std::fs::remove_file(&note);
            }
        });
    } else if !testing() {
        let _ = std::thread::Builder::new().name("update leftovers".into()).spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(3));
            for p in update::clean_leftovers(&exe(), &std::env::temp_dir()) {
                util::log(&format!("update: deleted leftover {}", p.display()));
            }
        });
    }
    // 1.x left over (READINESS S11): its other windows went on running from FastViewer.exe.old, and one of them
    // becomes 1.x's background copy (a second tray icon) when it is closed; 1.33's download folder stays in %TEMP%
    if !util::flag("--v1-quit-old") && (!testing() || util::arg("--v1-id").is_some()) {
        let _ = std::thread::Builder::new().name("1.x leftovers".into()).spawn(|| {
            if util::flag("--from-1x") {
                for l in clean_1x_downloads() {
                    util::log(&format!("1.x leftovers: {l}"));
                }
            }
            // at the start, then every 2 minutes for an hour (a 1.x window may be closed later)
            for round in 0..31 {
                if let Some(l) = quit_1x_background() {
                    util::log(&format!("1.x leftovers: {l}"));
                }
                if testing() && round >= 2 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_secs(if testing() { 1 } else { 120 }));
            }
        });
    }
    // the licence texts beside the exe (B9): an update (from 1.33, a beta or 2.0) brings only the exe
    if (!testing() || util::arg("--licence-dir").is_some()) && !util::flag("--licence-old") {
        let _ = std::thread::Builder::new().name("licences".into()).spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(if testing() { 0 } else { 4 }));
            for l in write_licences() {
                util::log(&format!("licences: {l}"));
            }
        });
    }
    if !testing() {
        // a moved FastViewer folder: the registration follows (only when FastViewer was added to Open with)
        let _ = std::thread::Builder::new().name("default app upkeep".into()).spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(5));
            match assoc::repair(&identity(), &assoc::FileTypes::fastviewer()) {
                Ok(v) => {
                    for l in v {
                        util::log(&format!("default app: {l}"));
                    }
                }
                Err(e) => kept_running(&format!("Default app upkeep: {}", e.detail())),
            }
        });
    }
}

// ---------------------------------------------------------------- 1.x left over (READINESS S11)

/// This Windows user's SID as text ("S-1-5-21-..."): 1.x's single-instance names hold it (Background.cs).
fn user_sid() -> Option<String> {
    use windows::Win32::Foundation::{CloseHandle, HANDLE, HLOCAL, LocalFree};
    use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
    use windows::Win32::Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_USER, TokenUser};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};
    unsafe {
        let mut tok = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut tok).ok()?;
        let mut len = 0u32;
        let _ = GetTokenInformation(tok, TokenUser, None, 0, &mut len);
        let mut buf = vec![0u8; len as usize];
        let ok = GetTokenInformation(tok, TokenUser, Some(buf.as_mut_ptr() as _), len, &mut len).is_ok();
        let _ = CloseHandle(tok);
        if !ok {
            return None;
        }
        let tu = &*(buf.as_ptr() as *const TOKEN_USER);
        let mut s = windows::core::PWSTR::null();
        ConvertSidToStringSidW(tu.User.Sid, &mut s).ok()?;
        let text = s.to_string().ok();
        let _ = LocalFree(Some(HLOCAL(s.0 as _)));
        text
    }
}

/// 1.x's background copy, if one runs: asked to quit with 1.x's own message ("\0quit" through its pipe, as 1.33's
/// updater asks it). Only where this 2.0 is FastViewer itself: FastViewer.exe, not the beta (FastViewer2.exe) and not
/// the copy that "Go back to FastViewer 1.33" keeps in a "FastViewer 2.0" folder (1.33 is the one in use then).
/// Tests: `--v1-id <name>` stands for 1.x's "FastViewer-<SID>".
fn quit_1x_background() -> Option<String> {
    let id = match util::arg("--v1-id").filter(|_| testing()) {
        Some(i) => i,
        None => {
            let me = exe();
            let named = me.file_name().is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("FastViewer.exe"));
            let kept = me.parent().and_then(|d| d.file_name()).is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case("FastViewer 2.0"));
            if !named || kept {
                return None;
            }
            format!("FastViewer-{}", user_sid()?)
        }
    };
    unsafe {
        use windows::Win32::Foundation::CloseHandle;
        use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
        let h = match OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, &windows::core::HSTRING::from(format!("Local\\{id}"))) {
            Ok(h) => h,
            Err(e) => {
                if testing() {
                    util::log(&format!("1.x leftovers: no 1.x background copy (Local\\{id}: {e})"));
                }
                return None;
            }
        };
        let _ = CloseHandle(h);
    }
    use std::io::Write;
    for _ in 0..20 {
        match std::fs::OpenOptions::new().write(true).open(format!(r"\\.\pipe\{id}-open")) {
            Ok(mut f) => {
                let sent = f.write_all(b"\0quit").and_then(|_| f.flush()).is_ok();
                return Some(format!("asked 1.x's background copy to quit: {}", if sent { "sent" } else { "couldn't send" }));
            }
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(100)),
        }
    }
    Some("1.x's background copy runs, but its pipe didn't answer".into())
}

/// 1.33's download folders ("%TEMP%\FastViewer-update-<32 hex>", which it leaves when it hands over to 2.0): deleted
/// after the update from 1.x. Tests: `--temp-dir`.
fn clean_1x_downloads() -> Vec<String> {
    // (a test run without its own --temp-dir never touches the real %TEMP%: review 19 Dec)
    let temp = match util::arg("--temp-dir").filter(|_| testing()) {
        Some(d) => PathBuf::from(d),
        None if testing() => return vec!["no --temp-dir: the real TEMP is left alone (a test)".into()],
        None => std::env::temp_dir(),
    };
    let mut log = Vec::new();
    for e in std::fs::read_dir(&temp).into_iter().flatten().flatten() {
        let n = e.file_name().to_string_lossy().into_owned();
        let Some(hex) = n.strip_prefix("FastViewer-update-") else { continue };
        if hex.len() != 32 || !hex.chars().all(|c| c.is_ascii_hexdigit()) || !e.path().is_dir() {
            continue;
        }
        match std::fs::remove_dir_all(e.path()) {
            Ok(()) => log.push(format!("deleted 1.33's download folder {n}")),
            Err(er) => log.push(format!("couldn't delete {n}: {er}")),
        }
    }
    log
}

// ---------------------------------------------------------------- licences (READINESS B9)

/// FastViewer's own licence (MIT) and every third-party part's, built into the exe (tools\make-licences.ps1 makes
/// the second before each release build).
pub const LICENSE_TEXT: &str = include_str!("../res/licences/LICENSE.txt");
pub const THIRD_PARTY_TEXT: &str = include_str!("../res/licences/Third-party licences.txt");

/// Writes "LICENSE.txt" and "Third-party licences.txt" beside the exe where they are missing or differ (a test: into
/// `--licence-dir`). A folder FastViewer can't write to is left as it is.
/// Whether a text file beside FastViewer is one of FastViewer's own (review 19 Dec: the exe may sit in any folder,
/// Downloads or the Desktop, where a LICENSE.txt or "What's new.txt" can be someone else's): LICENSE.txt is
/// FastViewer's MIT licence; the others name FastViewer at their top. A file of someone else's is never written
/// over or deleted.
fn fastviewer_text(f: &Path) -> bool {
    use std::io::Read;
    let mut b = Vec::new();
    if std::fs::File::open(f).and_then(|h| h.take(4096).read_to_end(&mut b)).is_err() {
        return false;
    }
    let t = String::from_utf8_lossy(&b);
    let name = f.file_name().map(|n| n.to_string_lossy().to_lowercase()).unwrap_or_default();
    if name == "license.txt" {
        return t.contains("MIT License") && t.contains("real4tk");
    }
    t.chars().take(400).collect::<String>().contains("FastViewer")
}

fn write_licences() -> Vec<String> {
    let mut log = Vec::new();
    let dir = match util::arg("--licence-dir").filter(|_| testing()) {
        Some(d) => PathBuf::from(d),
        None => match exe().parent() {
            Some(d) => d.to_path_buf(),
            None => return log,
        },
    };
    for (name, text) in [("LICENSE.txt", LICENSE_TEXT), ("Third-party licences.txt", THIRD_PARTY_TEXT)] {
        let f = dir.join(name);
        if std::fs::read(&f).is_ok_and(|b| b == text.as_bytes()) {
            continue;
        }
        // (missing, or FastViewer's own older one: written; someone else's file of that name is left alone)
        if f.exists() && !fastviewer_text(&f) && !util::flag("--licence-any-old") {
            log.push(format!("{name} beside FastViewer isn't FastViewer's: left as it is"));
            continue;
        }
        log.push(match std::fs::write(&f, text) {
            Ok(()) => format!("wrote {name}"),
            Err(e) => format!("couldn't write {name}: {e}"),
        });
    }
    log
}

// ---------------------------------------------------------------- the updater

#[derive(Clone, Debug, Default)]
pub enum Up {
    #[default]
    Idle,
    Checking {
        manual: bool,
    },
    /// "You have the latest version (2.0.1)." (said after "Check now" only)
    Latest {
        manual: bool,
    },
    /// "FastViewer 2.0.1 is available." + Update now
    Offer(update::Release),
    /// GitHub couldn't be asked: said after "Check now"; an automatic check tries again in 30 minutes.
    Failed {
        text: String,
        manual: bool,
        retry: bool,
    },
    Downloading {
        version: String,
        part: f32,
    },
    /// Verified and ready next to the running exe: the window saves what it has, then `install_and_start`.
    Downloaded {
        version: String,
    },
    Starting {
        version: String,
    },
    /// "Couldn't update: ..." (still this version, nothing changed)
    Error(String),
}

#[derive(Default)]
struct Shared {
    up: Up,
    changes: u64,
    owner: isize,
    cancel: Option<Arc<AtomicBool>>,
    /// A check reached GitHub at this time (seconds since 1970): the window writes lastUpdateCheck=.
    checked_at: Option<u64>,
    downloaded: Option<update::Downloaded>,
    /// The version being fetched (back to its offer when no window is left to go on).
    rel: Option<update::Release>,
}

static UP: Mutex<Option<Shared>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Shared) -> R) -> R {
    let mut g = UP.lock().unwrap();
    f(g.get_or_insert_with(Shared::default))
}

/// "Downloaded" needs a window to go on (it saves its things, then the new version is put in place). The one that asked may
/// be closed, or have a save dialog open, which drops the message: it is told again every second, another window if it is
/// gone; without any window the update is offered again later. (It stayed "busy" until FastViewer was quit: second code
/// review, A1.)
fn downloaded_watch() {
    let _ = std::thread::Builder::new().name("update go on".into()).spawn(|| {
        use windows::Win32::UI::WindowsAndMessaging::IsWindow;
        loop {
            std::thread::sleep(std::time::Duration::from_secs(1));
            if !matches!(state().1, Up::Downloaded { .. }) {
                return;
            }
            let there = |h: isize| h != 0 && unsafe { IsWindow(Some(HWND(h as _))) }.as_bool();
            let to = Some(with(|s| s.owner)).filter(|h| there(*h)).or_else(|| crate::app::windows_open().into_iter().find(|h| there(*h)));
            match to {
                Some(h) => {
                    with(|s| s.owner = h);
                    post(h, 0);
                }
                None => {
                    let (d, rel) = with(|s| (s.downloaded.take(), s.rel.clone()));
                    if let Some(d) = d {
                        let _ = std::fs::remove_file(&d.new_exe);
                    }
                    util::log("update: downloaded, but no window is open: offered again later");
                    set(rel.map(Up::Offer).unwrap_or(Up::Idle));
                    return;
                }
            }
        }
    });
}

fn set(up: Up) {
    if matches!(up, Up::Downloaded { .. }) {
        downloaded_watch();
    }
    let owner = with(|s| {
        s.up = up;
        s.changes += 1;
        s.owner
    });
    if owner != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(owner as _)), WM_APP_SYSTEM, WPARAM(0), LPARAM(0));
        }
    }
}

/// The last window is closed while the new version starts: this process waits for its answer, only it can put the old
/// version back (second code review, A6).
pub fn wait_for_start() {
    let t0 = std::time::Instant::now();
    while matches!(state().1, Up::Starting { .. }) && !crate::app::quitting() && t0.elapsed().as_secs() < 35 {
        std::thread::sleep(std::time::Duration::from_millis(50));
    }
}

/// (change count, what the updater is doing)
pub fn state() -> (u64, Up) {
    with(|s| (s.changes, s.up.clone()))
}

/// Did a check reach GitHub since the last call? Its time (seconds since 1970).
pub fn take_checked() -> Option<u64> {
    with(|s| s.checked_at.take())
}

pub fn owner() -> isize {
    with(|s| s.owner)
}

pub fn busy() -> bool {
    matches!(state().1, Up::Checking { .. } | Up::Downloading { .. } | Up::Downloaded { .. } | Up::Starting { .. })
}

/// Forget a said message (closed by the user).
pub fn dismiss() {
    if !busy() {
        with(|s| s.up = Up::Idle);
    }
}

/// A check may run: never in a test unless it has a local stand-in.
pub fn can_check() -> bool {
    !testing() || util::arg("--update-port").is_some()
}

fn updater() -> update::Updater {
    let mut u = update::Updater::new(VERSION);
    if let Some(p) = util::arg("--update-port").and_then(|p| p.parse::<u16>().ok()) {
        u.source = update::Source::local_test(p);
    }
    if testing() {
        u.state_file = util::arg("--update-state").map(PathBuf::from);
        if let Some(e) = util::arg("--update-exe") {
            u.exe = PathBuf::from(e);
        }
    }
    u
}

/// Is the automatic check due? (autoUpdate= / lastUpdateCheck= in 1.x's format)
pub fn due(s: &crate::settings::Settings) -> bool {
    let auto = s.line("autoUpdate") != Some("0");
    let last = s.line("lastUpdateCheck").and_then(|t| t.parse::<i64>().ok()).and_then(update::ticks_to_unix);
    can_check() && update::is_due(auto, last, now())
}

pub fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

pub fn ticks_now() -> String {
    update::unix_to_ticks(now()).to_string()
}

/// Asks GitHub for a newer version (worker thread). `manual` = "Check now": says "latest" too, offers a version that
/// didn't start here before.
pub fn check(owner: isize, manual: bool) {
    if !can_check() || busy() {
        return;
    }
    with(|s| s.owner = owner);
    set(Up::Checking { manual });
    let _ = std::thread::Builder::new().name("update check".into()).spawn(move || {
        let up = updater();
        let r = up.check(None);
        match r {
            Ok(update::Check::Available(rel)) => {
                with(|s| s.checked_at = Some(now()));
                util::log(&format!("update: {} is available ({}; failed here before: {})", rel.version.short(), rel.tag, rel.failed_before));
                if rel.failed_before && !manual {
                    set(Up::Idle);
                } else {
                    set(Up::Offer(rel));
                }
            }
            Ok(update::Check::UpToDate { newest, .. }) => {
                with(|s| s.checked_at = Some(now()));
                util::log(&format!("update: up to date ({VERSION}; newest found {:?})", newest.map(|v| v.short())));
                set(Up::Latest { manual });
            }
            Err(e) => {
                util::log(&format!("update: check failed: {}", e.detail()));
                let retry = e.retry_later();
                set(Up::Failed { text: fvlang::message(&e.plain()), manual, retry });
                // 1.x: a quiet second try half an hour later (an automatic check only)
                if retry && !manual {
                    let wait = if testing() { 3 } else { update::RETRY_AFTER_MINUTES * 60 };
                    std::thread::sleep(std::time::Duration::from_secs(wait));
                    if !busy() && due(&crate::settings::load().0) {
                        util::log("update: trying again");
                        check(owner, false);
                    }
                }
            }
        }
    });
}

/// "Update now": download and verify (worker thread), then `Up::Downloaded`.
pub fn download(owner: isize, rel: update::Release) {
    if busy() {
        return;
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let version = rel.version.short();
    with(|s| {
        s.owner = owner;
        s.cancel = Some(cancel.clone());
        s.rel = Some(rel.clone());
    });
    set(Up::Downloading { version: version.clone(), part: 0.0 });
    let _ = std::thread::Builder::new().name("update download".into()).spawn(move || {
        let up = updater();
        if rel.failed_before {
            up.forget_failed(&rel.version);
        }
        let mut shown = -1i32;
        let v2 = version.clone();
        let r = up.download(
            &rel,
            &mut |p: update::Progress| {
                let part = match (p.stage, p.total) {
                    (update::Stage::Downloading, Some(t)) if t > 0 => (p.done as f64 / t as f64 * 0.9) as f32,
                    (update::Stage::Downloading, _) => 0.0,
                    _ => 0.95,
                };
                let pc = (part * 100.0) as i32;
                if pc != shown {
                    shown = pc;
                    set(Up::Downloading { version: v2.clone(), part });
                }
            },
            Some(&cancel),
        );
        match r {
            Ok(d) => {
                util::log(&format!("update: {} downloaded and checked ({})", d.version.short(), d.checks.join(", ")));
                with(|s| s.downloaded = Some(d));
                set(Up::Downloaded { version });
            }
            Err(e) if cancel.load(Ordering::Relaxed) => {
                util::log(&format!("update: download cancelled ({})", e.detail()));
                set(Up::Idle);
            }
            Err(e) => {
                util::log(&format!("update: download failed: {}", e.detail()));
                set(Up::Error(fvlang::tf("upd.couldnt", &[("why", &fvlang::message(&e.plain()))])));
            }
        }
    });
}

pub fn cancel_download() {
    with(|s| {
        if let Some(c) = &s.cancel {
            c.store(true, Ordering::Relaxed);
        }
    });
}

/// After the window saved its settings: the new exe takes this one's place and starts on `file`; once it is up every
/// window closes (their usual closing saves places and where videos were left). A failure puts the old one back.
pub fn install_and_start(file: Option<PathBuf>) {
    let Some(d) = with(|s| s.downloaded.take()) else { return };
    let version = d.version.short();
    set(Up::Starting { version: version.clone() });
    let _ = std::thread::Builder::new().name("update install".into()).spawn(move || {
        let up = updater();
        // a beta copy (FastViewer2.exe) that found the final release: 2.0 goes where 1.x is, the beta goes away (B6)
        let takeover = takeover_target(&up, &d.version);
        if let Some(target) = &takeover {
            util::log(&format!("update: the beta takes over: {} goes to {}", d.version.short(), target.display()));
            if let Err(e) = keep_1x_copy(target) {
                let _ = std::fs::remove_file(&d.new_exe);
                util::log(&format!("update: install failed: {e}"));
                set(Up::Error(fvlang::tf("upd.couldnt", &[("why", &e)])));
                return;
            }
        }
        let beta_exe = up.exe.clone();
        let installed = match &takeover {
            Some(target) => up.install_to(d, target),
            None => up.install(d),
        };
        let inst = match installed {
            Ok(i) => i,
            Err(e) => {
                util::log(&format!("update: install failed: {}", e.detail()));
                set(Up::Error(fvlang::tf("upd.couldnt", &[("why", &fvlang::message(&e.plain()))])));
                return;
            }
        };
        let mut args: Vec<String> = Vec::new();
        if testing() {
            // a test's new copy stays a hidden test: its own log, the same scratch settings, never the user's files
            let a: Vec<String> = std::env::args_os().map(|a| a.to_string_lossy().into_owned()).skip(1).collect();
            let mut i = 0;
            while i < a.len() {
                match a[i].as_str() {
                    "--test" => {
                        args.extend(["--test".into(), "updated".into()]);
                        i += 2;
                    }
                    "--log" => {
                        args.extend(["--log".into(), format!("{}.new.txt", a.get(i + 1).cloned().unwrap_or_default())]);
                        i += 2;
                    }
                    x if x.starts_with("--") => {
                        args.push(a[i].clone());
                        if let Some(v) = a.get(i + 1).filter(|v| !v.starts_with("--")) {
                            args.push(v.clone());
                            i += 1;
                        }
                        i += 1;
                    }
                    _ => i += 1,
                }
            }
        }
        if takeover.is_some() {
            args.push("--remove-beta".into());
            args.push(beta_exe.to_string_lossy().into_owned());
        }
        args.extend(file.map(|f| f.to_string_lossy().into_owned()));
        match inst.launch(&args, &update::LaunchOptions::default()) {
            Ok(s) => {
                util::log(&format!("update: {version} started ({s:?}): closing this version"));
                crate::app::quit_all();
            }
            Err(e) => {
                util::log(&format!("update: {version} didn't start: {}", e.detail()));
                set(Up::Error(fvlang::tf("upd.couldnt", &[("why", &fvlang::message(&e.plain()))])));
            }
        }
    });
}

/// The beta take-over (READINESS B6, the user's decision of 19 Dec): a beta copy (any name but FastViewer.exe) that
/// installs a final release (no "-beta") puts it where 1.x's FastViewer.exe is (found by 1.x's own "Open with"
/// registration; a test names it with `--v1-exe`), else as FastViewer.exe beside the beta. None = an ordinary update
/// over the running exe. `--takeover-old`: the old way (2.0.0 installed as FastViewer2.exe; the test's control).
fn takeover_target(up: &update::Updater, v: &fvsystem::version::Version) -> Option<PathBuf> {
    if !v.pre.is_empty() || util::flag("--takeover-old") {
        return None;
    }
    if up.exe.file_name()?.eq_ignore_ascii_case("FastViewer.exe") {
        return None;
    }
    // (only a beta: a final copy under another name, "FastViewer (1).exe", was taken for one, its update went to
    // another FastViewer.exe and it offered the same update for ever. 20 Dec)
    let beta = up.current.is_prerelease() || up.exe.file_name()?.to_string_lossy().to_ascii_lowercase().starts_with("fastviewer2");
    if !beta && !util::flag("--takeover-name-old") {
        return None;
    }
    // (20 Dec 2026: a 1.x that was never added to "Open with" has no registration: 2.0.0 landed beside the beta and
    // the 1.x stayed, two FastViewers and no Go back. Then: the one 1.x FastViewer.exe Windows remembers opening
    // files with; several = not sure which, as before.)
    let found = if testing() {
        util::arg("--v1-exe").map(PathBuf::from).filter(|p| p.is_file())
    } else {
        assoc::registered_fastviewer_exe().or_else(|| if util::flag("--v1-find-old") { None } else { the_one_1x(assoc::shell_known_fastviewer_exes(), |p| file_version(p).is_some_and(|v| v.starts_with("1."))) })
    };
    Some(found.unwrap_or_else(|| up.exe.with_file_name("FastViewer.exe")))
}

/// The note of a beta copy that could not be removed yet (beside the settings file).
fn beta_left_file() -> PathBuf {
    crate::settings::path().with_file_name("beta-left.txt")
}

/// Written to the disk itself (a power cut left copies full of zeros: A8).
fn on_disk(p: &Path) -> std::io::Result<()> {
    std::fs::OpenOptions::new().write(true).open(p)?.sync_all()
}

/// Before 2.0 takes a 1.x's place: that 1.x is kept byte for byte in "FastViewer 1.x" beside it (as 1.33 does when
/// it updates itself), so Settings > Updates can go back. Nothing to keep when the target is not a 1.x.
fn keep_1x_copy(target: &Path) -> Result<(), String> {
    if !target.is_file() || !file_version(target).is_some_and(|v| v.starts_with("1.")) {
        return Ok(());
    }
    let dir = target.parent().ok_or("no folder")?.join("FastViewer 1.x");
    std::fs::create_dir_all(&dir).map_err(|e| fvlang::tf("upd.r.folder", &[("e", &e.to_string())]))?;
    let kept = dir.join("FastViewer.exe");
    std::fs::copy(target, &kept).and_then(|_| on_disk(&kept)).map_err(|e| format!("keeping FastViewer 1.x: {e}"))?;
    // the same note 1.33 leaves when it keeps itself (Updates.cs): the way back by hand, if 2.0 doesn't start at all
    let v = file_version(target).unwrap_or_default();
    let v = v.split('.').take(3).collect::<Vec<_>>().join(".");
    let note = format!(
        "How to go back to FastViewer {v}\r\n\r\nFastViewer 2.0 can take you back by itself: Settings > Updates > \"Go back to FastViewer {short}\".\r\n\r\nIf FastViewer 2.0 doesn't start at all, do it by hand:\r\n1. Quit FastViewer: if its icon is by the clock, right-click it and choose Quit.\r\n2. Copy FastViewer.exe from this folder over the FastViewer.exe in the folder above:\r\n   {exe}\r\n3. Open a photo or video as usual.\r\n\r\nYour settings, looks and recent files stay: both versions use the same ones.\r\n\r\nThis copy of FastViewer {v} was kept when the FastViewer 2.0 test version updated to the released 2.0.\r\n",
        short = v.split('.').take(2).collect::<Vec<_>>().join("."),
        exe = target.display()
    );
    let _ = std::fs::write(dir.join("How to go back.txt"), note);
    util::log(&format!("update: FastViewer {} kept in {}", file_version(target).unwrap_or_default(), kept.display()));
    Ok(())
}

/// The new FastViewer.exe after a beta take-over (`--remove-beta <beta exe>`, once the beta's process closed): the
/// beta exe and its update leftovers go; in a folder of its own, the beta zip's text files and the folder too
/// (only when nothing else is left in it); its "FastViewer 2.0" Open with / Default apps entry moves to this exe.
fn remove_beta(b: &Path) -> Vec<String> {
    let mut log = Vec::new();
    let me = exe();
    let name = b.file_name().map(|n| n.to_string_lossy().to_ascii_lowercase()).unwrap_or_default();
    if assoc::same_file(b, &me) || !name.starts_with("fastviewer2") || !name.ends_with(".exe") {
        log.push(format!("beta: {} is not a beta copy: left alone", b.display()));
        return log;
    }
    let mut gone = !b.exists();
    for _ in 0..40 {
        if gone || std::fs::remove_file(b).is_ok() {
            gone = true;
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    log.push(if gone { format!("beta: removed {}", b.display()) } else { format!("beta: {} still in use: left", b.display()) });
    for p in update::clean_leftovers(b, &std::env::temp_dir()) {
        log.push(format!("beta: removed leftover {}", p.display()));
    }
    if let (Some(bd), Some(md)) = (b.parent(), me.parent()) {
        if gone && !assoc::same_file(bd, md) {
            for n in ["What's new.txt", "Third-party licences.txt", "How to use FastViewer.txt", "LICENSE.txt"] {
                // (only FastViewer's own texts: a folder like Downloads may hold someone else's LICENSE.txt)
                let f = bd.join(n);
                if fastviewer_text(&f) || util::flag("--licence-any-old") {
                    let _ = std::fs::remove_file(&f);
                }
            }
            if std::fs::remove_dir(bd).is_ok() {
                log.push(format!("beta: removed the empty folder {}", bd.display()));
            }
        }
    }
    if testing() {
        log.push("beta: (test) the registry is left alone".into());
    } else {
        let bid = assoc::Identity::for_exe(b);
        let types = assoc::FileTypes::fastviewer();
        if assoc::status(&bid, &types).registered {
            match assoc::unregister(&bid, &types).and_then(|_| assoc::register(&identity(), &types)) {
                Ok(_) => log.push("beta: Open with / Default apps moved from FastViewer 2.0 to FastViewer".into()),
                Err(e) => log.push(format!("beta: moving Open with: {}", e.detail())),
            }
        }
    }
    log
}

// ---------------------------------------------------------------- going back to 1.x (FastViewer2-system decision 3)

/// `<FastViewer's folder>\FastViewer 1.x\FastViewer.exe`, kept by 1.33 when it updated to 2.0 (Some only while it is
/// there).
pub fn kept_1x() -> Option<PathBuf> {
    // only a 2.0 that took 1.x's place (FastViewer.exe): a side-by-side FastViewer2.exe beta never goes "back", even
    // when it was unpacked into a folder that happens to hold a "FastViewer 1.x" copy (fresh-eyes review, beta.1)
    if !testing() && !exe().file_name().is_some_and(|n| n.eq_ignore_ascii_case("FastViewer.exe")) {
        return None;
    }
    let dir = match util::arg("--kept-dir") {
        Some(d) if testing() => PathBuf::from(d),
        _ => exe().parent()?.to_path_buf(),
    };
    let f = dir.join("FastViewer 1.x").join("FastViewer.exe");
    f.is_file().then_some(f)
}

/// The 1.x among these, when it is the only one (two: it can't be told which is the user's).
pub fn the_one_1x(found: Vec<PathBuf>, is_1x: impl Fn(&Path) -> bool) -> Option<PathBuf> {
    let mut ones = found.into_iter().filter(|p| is_1x(p));
    let first = ones.next()?;
    ones.next().is_none().then_some(first)
}

/// Does this FastViewer version ("1.32.1.0") know the updater's self-check and hand-over? 1.33 and up do.
pub fn knows_handover(v: &str) -> bool {
    let mut n = v.split('.').map(|x| x.trim().parse::<u32>().unwrap_or(0));
    let (major, minor) = (n.next().unwrap_or(0), n.next().unwrap_or(0));
    major >= 2 || (major == 1 && minor >= 33)
}

#[cfg(test)]
mod tests {
    #[test]
    fn older_1x_is_started_plainly() {
        assert!(super::knows_handover("1.33.0.0"));
        assert!(super::knows_handover("1.34"));
        assert!(super::knows_handover("2.0.0"));
        assert!(!super::knows_handover("1.32.1.0"));
        assert!(!super::knows_handover("1.9"));
        assert!(!super::knows_handover(""));
    }

    #[test]
    fn an_unregistered_1x_is_found_when_it_is_the_only_one() {
        use std::path::{Path, PathBuf};
        let p = |s: &str| PathBuf::from(s);
        let is1 = |x: &Path| x.to_string_lossy().contains("one");
        assert_eq!(super::the_one_1x(vec![p("a/two/FastViewer.exe"), p("b/one/FastViewer.exe")], is1), Some(p("b/one/FastViewer.exe")));
        assert_eq!(super::the_one_1x(vec![p("a/one/FastViewer.exe"), p("b/one/FastViewer.exe")], is1), None);
        assert_eq!(super::the_one_1x(vec![p("a/two/FastViewer.exe")], is1), None);
        assert_eq!(super::the_one_1x(Vec::new(), is1), None);
    }
}

/// "1.33" from the kept copy's version resource (FileVersion), else "1.x".
pub fn kept_1x_version(f: &Path) -> String {
    file_version(f).map(|v| v.split('.').take(2).collect::<Vec<_>>().join(".")).unwrap_or_else(|| "1.x".into())
}

fn file_version(f: &Path) -> Option<String> {
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW};
    use windows::core::{HSTRING, w};
    let name = HSTRING::from(f.as_os_str());
    unsafe {
        let n = GetFileVersionInfoSizeW(&name, None);
        if n == 0 {
            return None;
        }
        let mut buf = vec![0u8; n as usize];
        GetFileVersionInfoW(&name, None, n, buf.as_mut_ptr() as _).ok()?;
        let mut p: *mut std::ffi::c_void = std::ptr::null_mut();
        let mut len = 0u32;
        if !VerQueryValueW(buf.as_ptr() as _, w!("\\"), &mut p, &mut len).as_bool() || p.is_null() {
            return None;
        }
        let fi = &*(p as *const VS_FIXEDFILEINFO);
        Some(format!("{}.{}.{}", fi.dwFileVersionMS >> 16, fi.dwFileVersionMS & 0xFFFF, fi.dwFileVersionLS >> 16))
    }
}

/// Sets (or with `None` removes) one line in 1.x's settings.ini (1.33 reads `wentBackFrom=` there: that 2.0 isn't
/// offered again by itself). Only that line changes, through the shared store (phase 5 review: this used to rewrite
/// the whole file). Returns the old value (no file = nothing to do).
fn v1_line(key: &str, value: Option<&str>) -> Option<String> {
    crate::settings::set_v1_line(key, value).flatten()
}

/// "Go back to FastViewer 1.33" (worker thread; the window saved its settings first): this 2.0 is kept in
/// "FastViewer 2.0\FastViewer.exe" next to FastViewer.exe, the kept 1.x copy takes FastViewer.exe's place (a copy:
/// the backup stays), 1.x starts on `file` and this process closes. If 1.x doesn't start, everything is put back.
pub fn go_back(owner: isize, file: Option<PathBuf>) {
    if busy() {
        return;
    }
    let Some(one) = kept_1x() else { return };
    with(|s| s.owner = owner);
    let v1 = kept_1x_version(&one);
    set(Up::Starting { version: v1.clone() });
    let _ = std::thread::Builder::new().name("go back".into()).spawn(move || match go_back_now(&one, file) {
        Ok(()) => {
            util::log(&format!("go back: FastViewer {v1} started: closing 2.0"));
            crate::app::quit_all();
        }
        Err(e) => {
            util::log(&format!("go back: {e}"));
            kept_running(&format!("Go back to FastViewer {v1}: {e}"));
            set(Up::Error(fvlang::tf("upd.couldntGoBack", &[("v1", &v1.to_string()), ("e", &e.to_string())])));
        }
    });
}

/// The crash-loop guard's Yes (crashguard.rs): the same as Go back, before any window (main thread, blocking).
pub fn go_back_at_start(one: &Path, file: Option<PathBuf>) -> Result<(), String> {
    go_back_now(one, file)
}

fn go_back_now(one: &Path, file: Option<PathBuf>) -> Result<(), String> {
    let me = match util::arg("--update-exe").filter(|_| testing()) {
        Some(e) => PathBuf::from(e),
        None => exe(),
    };
    let dir = me.parent().ok_or("no folder")?.to_path_buf();
    // (20 Dec 2026: a kept 1.x older than 1.33, from a beta's take-over, knows neither the self-check nor the
    // hand-over: it opened a window for 20 s, was closed, and Go back failed. Such a copy is put back and started
    // plainly, without those two steps.)
    let modern = file_version(one).map(|v| knows_handover(&v)).unwrap_or(true);
    if modern {
        // the kept copy must start at all before anything is changed
        let answer = update::selfcheck(one, 20_000)?;
        if !answer.starts_with("FastViewer 1.") {
            return Err(format!("the kept copy answered \"{}\"", answer.trim()));
        }
    }
    let two_dir = dir.join("FastViewer 2.0");
    std::fs::create_dir_all(&two_dir).map_err(|e| fvlang::tf("upd.r.folder", &[("e", &e.to_string())]))?;
    let kept_two = two_dir.join("FastViewer.exe");
    // an older kept 2.0 makes way for this one
    if kept_two.exists() {
        std::fs::remove_file(&kept_two).map_err(|e| fvlang::tf("upd.r.inUse", &[("e", &e.to_string())]))?;
    }
    let old_line = v1_line("wentBackFrom", Some(VERSION));
    let undo_line = || {
        let _ = v1_line("wentBackFrom", old_line.as_deref());
    };
    // a running exe may be renamed (the updater's swap)
    if let Err(e) = std::fs::rename(&me, &kept_two) {
        undo_line();
        return Err(fvlang::tf("upd.r.aside", &[("e", &e.to_string())]));
    }
    if let Err(e) = std::fs::copy(one, &me).and_then(|_| on_disk(&me)) {
        let _ = std::fs::remove_file(&me);
        let _ = std::fs::rename(&kept_two, &me);
        undo_line();
        return Err(fvlang::tf("upd.r.put", &[("e", &e.to_string())]));
    }
    if !modern {
        let args: Vec<String> = file.map(|f| f.to_string_lossy().into_owned()).into_iter().collect();
        if testing() && util::flag("--go-back-nostart") {
            util::log(&format!("go back: (test) an older 1.x would start now with {args:?}"));
            return Ok(());
        }
        return match std::process::Command::new(&me).args(&args).spawn() {
            Ok(_) => Ok(()),
            Err(e) => {
                let _ = std::fs::remove_file(&me);
                let back = std::fs::rename(&kept_two, &me);
                undo_line();
                Err(match back {
                    Ok(()) => fvlang::tf("upd.r.start", &[("e", &e.to_string())]),
                    Err(b) => format!("it didn't start: {e}; and FastViewer 2.0 couldn't be put back: it is at {} ({b})", kept_two.display()),
                })
            }
        };
    }
    let mut args = vec!["--from-2x".to_string()];
    if testing() {
        // 1.33 with --settings is a test run too: a hidden window on the test's settings file, never GitHub
        args.push("--settings".into());
        args.push(crate::settings::path().to_string_lossy().into_owned());
    }
    args.extend(file.map(|f| f.to_string_lossy().into_owned()));
    let opt = update::LaunchOptions { no_window: testing(), ..Default::default() };
    match update::start_handover(&me, &kept_two, &args, &opt) {
        Ok(_) => Ok(()),
        Err(e) => {
            let _ = std::fs::remove_file(&me);
            let back = std::fs::rename(&kept_two, &me);
            undo_line();
            Err(match back {
                Ok(()) => fvlang::tf("upd.r.start", &[("e", &e.to_string())]),
                Err(b) => format!("it didn't start: {e}; and FastViewer 2.0 couldn't be put back: it is at {} ({b})", kept_two.display()),
            })
        }
    }
}

// ---------------------------------------------------------------- default app (Settings > Default app, the welcome offer)

/// The file types: FastViewer's, or made-up ones in a test run (registry writes from a test are real: never the
/// user's own types, and a test removes what it added).
pub fn types() -> assoc::FileTypes {
    if testing() {
        let one = |e: &str| vec![e.to_string()];
        return assoc::FileTypes { photos: one(".fv2systestp"), videos: one(".fv2systestv"), music: one(".fv2systestm") };
    }
    assoc::FileTypes::fastviewer()
}

/// The names registered under: 1.x's for FastViewer.exe, "FastViewer 2.0" for any other name; a test's own made-up names.
pub fn reg_identity() -> assoc::Identity {
    if testing() {
        return assoc::Identity::test(&exe());
    }
    identity()
}

static ASSOC: Mutex<Option<assoc::Status>> = Mutex::new(None);
static ASSOC_ASKED: AtomicBool = AtomicBool::new(false);
static NOTES: Mutex<Vec<(isize, String)>> = Mutex::new(Vec::new());
static CLIP: Mutex<Option<(isize, String)>> = Mutex::new(None);

/// wParam of WM_APP_SYSTEM: 0 the updater, 1 "closed unexpectedly last time", 2 a text for the clipboard,
/// 3 the default-app state, 4 a note to say, 9 the beta's first-start card, 10 the Info pane's video facts are known.
pub fn post_to(owner: isize, what: usize) {
    post(owner, what);
}
fn post(owner: isize, what: usize) {
    if owner != 0 {
        unsafe {
            let _ = PostMessageW(Some(HWND(owner as _)), WM_APP_SYSTEM, WPARAM(what), LPARAM(0));
        }
    }
}

fn note(owner: isize, text: String) {
    NOTES.lock().unwrap().push((owner, text));
    post(owner, 4);
}

pub fn take_notes(owner: isize) -> Vec<String> {
    let mut g = NOTES.lock().unwrap();
    let (mine, rest): (Vec<_>, Vec<_>) = g.drain(..).partition(|(h, _)| *h == owner);
    *g = rest;
    mine.into_iter().map(|(_, t)| t).collect()
}

pub fn take_clip(owner: isize) -> Option<String> {
    let mut g = CLIP.lock().unwrap();
    if g.as_ref().is_some_and(|(h, _)| *h == owner) { g.take().map(|(_, t)| t) } else { None }
}

/// The last known state (None until the first look; `assoc_refresh` asks again).
pub fn assoc_status() -> Option<assoc::Status> {
    ASSOC.lock().unwrap().clone()
}

/// Is FastViewer the default viewer? None = not known yet (asked on a worker thread once).
pub fn is_default_viewer(owner: isize) -> Option<bool> {
    if let Some(f) = util::arg("--default").filter(|_| testing()) {
        return Some(f == "yes");
    }
    let st = ASSOC.lock().unwrap().as_ref().map(|s| s.is_default_viewer);
    if st.is_none() && !ASSOC_ASKED.swap(true, Ordering::SeqCst) {
        assoc_refresh(owner);
    }
    st
}

/// Reads the registration and what each type opens with (worker thread), then tells `owner`.
pub fn assoc_refresh(owner: isize) {
    ASSOC_ASKED.store(true, Ordering::SeqCst);
    let _ = std::thread::Builder::new().name("default app status".into()).spawn(move || {
        let st = assoc::status(&reg_identity(), &types());
        util::log(&format!("default app: registered {} here {} photos {:?} videos {:?} music {:?} default viewer {}", st.registered, st.points_here, st.photos, st.videos, st.music, st.is_default_viewer));
        *ASSOC.lock().unwrap() = Some(st);
        post(owner, 3);
    });
}

/// "Add to Open with" (and the first half of "Open Default apps" / the welcome offer): register, then maybe open
/// Windows' Default apps with its hint.
pub fn assoc_add(owner: isize, open_default_apps: bool) {
    let _ = std::thread::Builder::new().name("default app add".into()).spawn(move || {
        let id = reg_identity();
        match assoc::register(&id, &types()) {
            Ok(r) => {
                util::log(&format!("default app: registered {} types as {}", r.types, id.display_name));
                if open_default_apps {
                    if testing() {
                        util::log(&format!("default app: would open {}", assoc::default_apps_link(&id)));
                    } else if let Err(e) = assoc::open_default_apps(&id) {
                        kept_running(&format!("Open Default apps: {}", e.detail()));
                    }
                    note(owner, fvlang::message(&assoc::default_apps_hint(&id)));
                } else {
                    note(owner, fvlang::tf("def.added", &[("name", &id.display_name.to_string())]));
                }
            }
            Err(e) => {
                kept_running(&format!("Add to Open with: {}", e.detail()));
                note(owner, fvlang::tf("def.couldntAdd", &[("name", &id.display_name.to_string()), ("why", &fvlang::message(&e.plain()))]));
            }
        }
        let st = assoc::status(&id, &types());
        *ASSOC.lock().unwrap() = Some(st);
        post(owner, 3);
    });
}

/// "Remove from Open with".
pub fn assoc_remove(owner: isize) {
    let _ = std::thread::Builder::new().name("default app remove".into()).spawn(move || {
        let id = reg_identity();
        match assoc::unregister(&id, &types()) {
            Ok(u) => {
                util::log(&format!("default app: removed {:?}, still chosen {:?}", u.removed, u.still_chosen));
                note(owner, fvlang::message(&u.plain(&id.display_name)));
            }
            Err(e) => {
                kept_running(&format!("Remove from Open with: {}", e.detail()));
                note(owner, fvlang::tf("def.couldntRemove", &[("name", &id.display_name.to_string()), ("why", &fvlang::message(&e.plain()))]));
            }
        }
        let st = assoc::status(&id, &types());
        *ASSOC.lock().unwrap() = Some(st);
        post(owner, 3);
    });
}

// ---------------------------------------------------------------- the error report

/// Settings > About's first sentence: "No errors in the last 30 days." / "3 errors in the last 30 days, the last on ...".
pub fn error_summary() -> String {
    fvlang::message(&error_log().summary())
}

/// "Copy error report": made on a worker thread (Windows, graphics card, screens), then put on the clipboard by the
/// window (WM_APP_SYSTEM 2).
pub fn copy_report(owner: isize) {
    let _ = std::thread::Builder::new().name("error report".into()).spawn(move || {
        let text = error_log().report(&report::SysInfo::gather());
        util::log(&format!("error report: {} characters", text.chars().count()));
        *CLIP.lock().unwrap() = Some((owner, text));
        post(owner, 2);
    });
}

/// Once, at the first window: FastViewer closed because of an error last time (in the last 7 days, not said yet).
pub fn check_closed_last_time(owner: isize) {
    let _ = std::thread::Builder::new().name("closed last time".into()).spawn(move || {
        if let Some(e) = error_log().closed_last_time() {
            util::log(&format!("errors: closed unexpectedly last time ({}: {})", e.when, e.text.lines().next().unwrap_or("")));
            post(owner, 1);
        }
    });
}

/// The Credits card's text.
pub fn credits_text() -> String {
    // (fvsystem::credits::text's own form, each part through the language in use)
    use fvlang::message as m;
    fvsystem::credits::credits()
        .iter()
        .map(|c| format!("{}: {} ({}{}).", m(c.for_what), m(c.what), m(c.licence), if c.licence.starts_with("CC") { format!(", {}", c.link) } else { String::new() }))
        .collect::<Vec<_>>()
        .join(" ")
}

static ASSOC_AT: Mutex<Option<std::time::Instant>> = Mutex::new(None);

/// Settings > Default app is built: look again unless a look was taken in the last 10 s (the page is rebuilt when it
/// arrives, so it must not ask again then).
pub fn assoc_refresh_if_old(owner: isize) {
    let mut g = ASSOC_AT.lock().unwrap();
    if g.map(|t| t.elapsed().as_secs() < 10).unwrap_or(false) {
        return;
    }
    *g = Some(std::time::Instant::now());
    drop(g);
    assoc_refresh(owner);
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
// ============================================================================================================
#[cfg(test)]
mod s1_owner_gone {
    use super::*;

    /// A1: the window that clicked "Update now" is closed when the download is ready. Should: the updater doesn't stay
    /// busy (installed by another window, or back to the offer). Now: `Downloaded` for as long as the process lives.
    #[test]
    fn s1_a1_the_window_that_asked_is_gone() {
        with(|s| s.owner = 0x7FFF_FFF0); // no such window
        set(Up::Downloaded { version: "2.0.1".into() });
        std::thread::sleep(std::time::Duration::from_secs(4));
        println!("4 s later: {:?}, busy {}", state().1, busy());
        assert!(!busy(), "stuck: Check now, Update now and Go back do nothing any more");
    }
}
