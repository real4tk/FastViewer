// The crash-loop guard (READINESS B4): a 2.0 that closes unexpectedly at every start must still offer the way back
// to the kept 1.x copy, because Go back lives in Settings > Updates, which such a 2.0 never reaches.
//
// Each normal start leaves a marker, `<dir>\run-<pid>.txt` holding the process's start time; a clean end (the last
// window closed, the tray's Quit, an update or Go back, Windows shutting down or signing out) removes it. At the next
// start a marker whose process is gone is an unclean end (a crash, a hang killed in Task Manager, power lost):
// `unclean.txt` counts them in a row, a clean end sets it back to 0. After two in a row, and only where 2.0 took 1.x's
// place (a "FastViewer 1.x" copy is kept), FastViewer asks before it opens anything:
//   "FastViewer 2.0 closed unexpectedly the last two times it ran. Go back to FastViewer 1.33? ..." Yes / No.
// Yes = Go back (system.rs, the same as Settings > Updates); No = the count starts again (asked again after two more).
//
// <dir> = %LOCALAPPDATA%\FastViewer2; a test run only with `--crash-dir <dir>` (and `--crash-answer yes|no` instead of
// the question). `--crash-guard-old`: no guard (the test's control).
use crate::util;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

static MARK: Mutex<Option<PathBuf>> = Mutex::new(None);

fn dir() -> Option<PathBuf> {
    // (--crash-dir and --crash-answer are for test runs only)
    if let Some(d) = util::arg("--crash-dir").filter(|_| util::arg("--test").is_some()) {
        return Some(PathBuf::from(d));
    }
    if util::arg("--test").is_some() || util::flag("--demo") {
        return None;
    }
    std::env::var_os("LOCALAPPDATA").map(|l| PathBuf::from(l).join("FastViewer2"))
}

/// The start time of a running process (FILETIME ticks), None when it is gone.
fn started(pid: u32) -> Option<u64> {
    use windows::Win32::Foundation::{CloseHandle, FILETIME};
    use windows::Win32::System::Threading::{GetExitCodeProcess, GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut c, mut e, mut k, mut u) = (FILETIME::default(), FILETIME::default(), FILETIME::default(), FILETIME::default());
        let mut code = 0u32;
        let alive = GetExitCodeProcess(h, &mut code).is_ok() && code == 259; // STILL_ACTIVE
        let ok = GetProcessTimes(h, &mut c, &mut e, &mut k, &mut u).is_ok();
        let _ = CloseHandle(h);
        (alive && ok).then_some(((c.dwHighDateTime as u64) << 32) | c.dwLowDateTime as u64)
    }
}

fn read_count(d: &Path) -> u32 {
    std::fs::read_to_string(d.join("unclean.txt")).ok().and_then(|t| t.trim().parse().ok()).unwrap_or(0)
}

fn write_count(d: &Path, n: u32) {
    let _ = std::fs::write(d.join("unclean.txt"), n.to_string());
}

/// main(), once the file was not handed to a running FastViewer and before any window: counts the unclean ends,
/// leaves this start's marker, and asks when 2.0 closed unexpectedly twice in a row. True = Go back started: quit.
pub fn start(file: Option<&Path>) -> bool {
    if util::flag("--crash-guard-old") {
        return false;
    }
    let Some(d) = dir() else { return false };
    let _ = std::fs::create_dir_all(&d);
    let mut n = read_count(&d);
    let me = std::process::id();
    let mut found = 0;
    if let Ok(rd) = std::fs::read_dir(&d) {
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            let Some(pid) = name.strip_prefix("run-").and_then(|s| s.strip_suffix(".txt")).and_then(|s| s.parse::<u32>().ok()) else { continue };
            if pid == me {
                continue;
            }
            let t: Option<u64> = std::fs::read_to_string(e.path()).ok().and_then(|s| s.trim().parse().ok());
            // (an unreadable marker from the last minute: another start writing it, not an end)
            let fresh = e.metadata().and_then(|m| m.modified()).ok().and_then(|m| m.elapsed().ok()).is_some_and(|a| a.as_secs() < 60);
            if t.is_none() && fresh {
                continue;
            }
            // still running (another FastViewer process, e.g. one that is updating): not an end at all
            if t.is_some() && started(pid) == t {
                continue;
            }
            found += 1;
            let _ = std::fs::remove_file(e.path());
        }
    }
    if found > 0 {
        n += found;
        write_count(&d, n);
        util::log(&format!("crash guard: {found} unclean end(s) found, {n} in a row"));
    }
    let mark = d.join(format!("run-{me}.txt"));
    // (written whole under another name, then renamed: another FastViewer starting at the same moment, e.g. several
    // files opened at once from Explorer, never reads it half-written; no start time known: no marker at all, else
    // the others would take this live one for an unclean end. Review 19 Dec.)
    if let Some(t) = started(me) {
        let tmp = d.join(format!("run-{me}.tmp"));
        if std::fs::write(&tmp, t.to_string()).is_ok() && std::fs::rename(&tmp, &mark).is_ok() {
            *MARK.lock().unwrap_or_else(|e| e.into_inner()) = Some(mark);
        } else {
            let _ = std::fs::remove_file(&tmp);
        }
    }
    // (the unclean ends were another version's: this one was just put in place by an update: second code review, S1 NEW-2)
    if n >= 2 && fvsystem::update::arrival().is_some() {
        util::log("crash guard: started by an update: the count starts again");
        write_count(&d, 0);
        return false;
    }
    if n < 2 {
        return false;
    }
    let Some(one) = crate::system::kept_1x() else {
        util::log("crash guard: no kept 1.x copy: nothing to offer");
        return false;
    };
    let v1 = crate::system::kept_1x_version(&one);
    let yes = match util::arg("--crash-answer").filter(|_| util::arg("--test").is_some()) {
        Some(a) => {
            util::log(&format!("crash guard: asked about going back to {v1} (test answer: {a})"));
            a == "yes"
        }
        None => unsafe {
            use windows::Win32::UI::WindowsAndMessaging::*;
            let text = format!("{}\n\n{}", fvlang::t("sys.crashLoop"), fvlang::tf("sys.crashLoopAsk", &[("v1", &v1)]));
            util::log(&format!("crash guard: asked about going back to {v1}"));
            MessageBoxW(None, &windows::core::HSTRING::from(text), &windows::core::HSTRING::from("FastViewer"), MB_YESNO | MB_ICONWARNING | MB_SETFOREGROUND) == IDYES
        },
    };
    // either way the count starts again: No = try 2.0 twice more before asking again
    write_count(&d, 0);
    if !yes {
        return false;
    }
    match crate::system::go_back_at_start(&one, file.map(Path::to_path_buf)) {
        Ok(()) => {
            util::log(&format!("crash guard: FastViewer {v1} started: closing"));
            clean_end();
            true
        }
        Err(e) => {
            util::log(&format!("crash guard: go back: {e}"));
            crate::system::kept_running(&format!("Go back to FastViewer {v1} (after two unexpected closes): {e}"));
            false
        }
    }
}

/// A clean end: the marker goes and the count starts again. main()'s end, and WM_ENDSESSION (Windows ends the
/// process without letting main() finish).
pub fn clean_end() {
    if let Some(m) = MARK.lock().unwrap_or_else(|e| e.into_inner()).take() {
        let _ = std::fs::remove_file(&m);
        if let Some(d) = m.parent() {
            write_count(d, 0);
        }
    }
}
