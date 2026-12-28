// Errors and the error report, as 1.x 1.28.0 does it (Report.cs), for 2.0:
// - errors.txt in %LOCALAPPDATA%\FastViewer2 (1.x's format: "yyyy-MM-dd HH:mm:ss FastViewer <version> (kept running|
//   closed)", the text, a blank line), at most 30 a minute, over 1 MB the old part moves to errors.old.txt.
// - A Rust panic (2.0 is built with panic = "abort", so a panic always closes FastViewer) and a Windows crash (access
//   violation and the like) are written as "(closed)" with where it happened: the panic's file:line and the stack as
//   FastViewer2.exe+offset (fvsys symbolize turns offsets back into function names with the build's .pdb).
// - "FastViewer closed unexpectedly last time." is offered once (errors.seen remembers the newest one told).
// - The report: version, Windows, processor, graphics, screens, the newest errors of 30 days grouped, every outside
//   path, the user's name and the PC's name taken out, at most 1900 characters inside ``` (one Discord message).
// Nothing is sent anywhere: the app copies the text to the clipboard and the user pastes it.

use crate::ffi::*;
use crate::reg::Key;
use crate::util;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, Ordering};

pub const MOST_CHARS: usize = 1900;
const MOST_PER_MINUTE: u32 = 30;
const ROTATE_AT: u64 = 1 << 20;

#[derive(Debug, Clone)]
pub struct Entry {
    /// "2026-11-30 14:05:09" (local time)
    pub when: String,
    pub version: String,
    pub closed: bool,
    pub text: String,
}

/// Where errors are written, and the version they are written under.
#[derive(Debug, Clone)]
pub struct ErrorLog {
    pub file: PathBuf,
    pub version: String,
    /// FastViewer's own folders: kept in reports under these short names.
    pub known: Vec<(PathBuf, String)>,
}

static MINUTE: Mutex<(u64, u32)> = Mutex::new((0, 0));
static LOG: Mutex<Option<ErrorLog>> = Mutex::new(None);
static WRITING: AtomicU32 = AtomicU32::new(0);

impl ErrorLog {
    /// %LOCALAPPDATA%\FastViewer2\errors.txt for the app; FastViewer's folders as known places.
    pub fn new(version: &str) -> ErrorLog {
        let local = util::local_app_data().join("FastViewer2");
        let mut log = ErrorLog::at(local.join("errors.txt"), version);
        log.known.push((util::app_data().join("FastViewer2"), "%APPDATA%\\FastViewer2".into()));
        log.known.push((util::local_app_data().join("FastViewer"), "%LOCALAPPDATA%\\FastViewer".into()));
        log.known.push((util::app_data().join("FastViewer"), "%APPDATA%\\FastViewer".into()));
        log
    }

    /// Any file (tests).
    pub fn at(file: PathBuf, version: &str) -> ErrorLog {
        let mut known = vec![];
        if let Some(d) = file.parent() {
            known.push((d.to_path_buf(), "%LOCALAPPDATA%\\FastViewer2".into()));
        }
        known.push((std::env::temp_dir().join("FastViewer2"), "%TEMP%\\FastViewer2".into()));
        if let Some(d) = std::env::current_exe().ok().and_then(|e| e.parent().map(Path::to_path_buf)) {
            known.push((d, "<FastViewer's folder>".into()));
        }
        ErrorLog { file, version: version.to_string(), known }
    }

    /// An error FastViewer handled and carried on after (1.x: "kept running").
    pub fn kept_running(&self, text: &str) {
        self.write(false, text);
    }

    /// FastViewer is closing because of it.
    pub fn closed(&self, text: &str) {
        self.write(true, text);
    }

    fn write(&self, closed: bool, text: &str) {
        {
            let now = util::now_unix() / 60;
            let mut m = MINUTE.lock().unwrap_or_else(|e| e.into_inner());
            if m.0 != now {
                *m = (now, 0);
            }
            m.1 += 1;
            if m.1 > MOST_PER_MINUTE && !closed {
                return;
            }
        }
        let _ = (|| -> std::io::Result<()> {
            if let Some(d) = self.file.parent() {
                std::fs::create_dir_all(d)?;
            }
            if std::fs::metadata(&self.file).map(|m| m.len() > ROTATE_AT).unwrap_or(false) {
                std::fs::copy(&self.file, old_file(&self.file))?;
                std::fs::remove_file(&self.file)?;
            }
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&self.file)?;
            let body = text.replace("\r\n", "\n").replace('\n', "\r\n");
            write!(
                f,
                "{} FastViewer {} ({})\r\n{}\r\n\r\n",
                util::local_stamp(),
                self.version,
                if closed { "closed" } else { "kept running" },
                body.trim_end()
            )?;
            f.flush()
        })();
    }

    /// Every entry of errors.old.txt and errors.txt, oldest first.
    pub fn read(&self) -> Vec<Entry> {
        let mut out = Vec::new();
        for f in [old_file(&self.file), self.file.clone()] {
            if let Ok(t) = std::fs::read_to_string(&f) {
                out.extend(parse_entries(&t));
            }
        }
        out.sort_by(|a, b| a.when.cmp(&b.when));
        out
    }

    /// The Settings > About card's first sentence: "No errors in the last 30 days." / "3 errors in the last 30
    /// days, the last on 30 Nov at 14:05."
    pub fn summary(&self) -> String {
        let now = util::stamp_seconds(&util::local_stamp()).unwrap_or(0);
        let recent: Vec<Entry> = self.read().into_iter().filter(|e| within_days(&e.when, now, 30)).collect();
        match recent.last() {
            None => "No errors in the last 30 days.".into(),
            Some(last) => format!(
                "{} error{} in the last 30 days, the last on {}.",
                recent.len(),
                if recent.len() == 1 { "" } else { "s" },
                day_words(&last.when)
            ),
        }
    }

    /// At start-up: Some(entry) once if FastViewer closed because of an error in the last 7 days and the user wasn't
    /// told yet ("FastViewer closed unexpectedly last time." + Copy error report). Remembers it in errors.seen.
    pub fn closed_last_time(&self) -> Option<Entry> {
        let last = self.read().pop()?;
        let now = util::stamp_seconds(&util::local_stamp()).unwrap_or(0);
        if !last.closed || !within_days(&last.when, now, 7) {
            return None;
        }
        let seen_file = self.file.with_file_name("errors.seen");
        let seen = std::fs::read_to_string(&seen_file).unwrap_or_default();
        if seen.trim() >= last.when.as_str() {
            return None;
        }
        let _ = std::fs::write(&seen_file, &last.when);
        Some(last)
    }

    /// The report text (see the top of this file). `info` = SysInfo::gather() (or a fixed one in tests).
    pub fn report(&self, info: &SysInfo) -> String {
        build_report(&self.read(), info, &self.version, &util::local_stamp(), &Scrubber::new(&self.known))
    }

    /// Makes this the log that panics and crashes are written to.
    pub fn install_handlers(self) {
        *LOG.lock().unwrap_or_else(|e| e.into_inner()) = Some(self);
        install_panic_hook();
        unsafe { SetUnhandledExceptionFilter(Some(crash_filter)) };
    }
}

fn old_file(f: &Path) -> PathBuf {
    f.with_file_name(format!("{}.old.txt", f.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "errors".into())))
}

/// Reads 1.x-format entries.
pub fn parse_entries(text: &str) -> Vec<Entry> {
    let mut out: Vec<Entry> = Vec::new();
    for line in text.split('\n') {
        let l = line.trim_end_matches('\r');
        if let Some(h) = header(l) {
            out.push(h);
        } else if let Some(cur) = out.last_mut() {
            cur.text.push_str(l);
            cur.text.push('\n');
        }
    }
    for e in &mut out {
        e.text = e.text.trim().to_string();
    }
    out
}

fn header(l: &str) -> Option<Entry> {
    // "2026-11-30 14:05:09 FastViewer 2.0.0-dev.1 (kept running)"
    // (`get`: byte 19 of an ordinary text line can be the middle of a letter, "video jammed: Отпуск.mp4 at ..."; cutting
    // there ended FastViewer at every start: second code review, 27 Dec 2026, P2)
    if l.len() < 19 + 12 || l.get(..19).and_then(util::stamp_seconds).is_none() {
        return None;
    }
    let rest = l[19..].strip_prefix(" FastViewer ")?;
    let (version, tail) = rest.split_once(' ')?;
    let closed = match tail.trim() {
        "(closed)" => true,
        "(kept running)" => false,
        _ => return None,
    };
    Some(Entry { when: l[..19].to_string(), version: version.to_string(), closed, text: String::new() })
}

fn within_days(when: &str, now: i64, days: i64) -> bool {
    util::stamp_seconds(when).is_some_and(|t| now - t <= days * 86400)
}

const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];

/// "2026-11-30 14:05:09" -> "30 Nov at 14:05" (1.x's "d MMM 'at' HH:mm").
pub fn day_words(when: &str) -> String {
    let m: usize = when.get(5..7).and_then(|s| s.parse().ok()).unwrap_or(1);
    let d: u32 = when.get(8..10).and_then(|s| s.parse().ok()).unwrap_or(1);
    format!("{d} {} at {}", MONTHS[(m.clamp(1, 12)) - 1], when.get(11..16).unwrap_or(""))
}

// ---------------------------------------------------------------- the PC

#[derive(Debug, Clone, Default)]
pub struct SysInfo {
    pub windows: String,
    pub processor: String,
    pub graphics: Vec<String>,
    /// "1920x1080 at 144 Hz"
    pub screens: Vec<String>,
}

impl SysInfo {
    pub fn gather() -> SysInfo {
        SysInfo { windows: windows_name(), processor: processor(), graphics: graphics(), screens: screens() }
    }
}

/// "Windows 10 Pro 22H2 (build 19045.6456), 64-bit" (Windows 11 calls itself 10 in the registry: builds >= 22000 are 11).
pub fn windows_name() -> String {
    let Some(k) = Key::open(HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows NT\CurrentVersion", false) else { return "Windows".into() };
    let mut product = k.get("ProductName").unwrap_or_else(|| "Windows".into());
    let display = k.get("DisplayVersion").or_else(|| k.get("ReleaseId"));
    let build = k.get("CurrentBuildNumber").unwrap_or_default();
    if build.parse::<u32>().unwrap_or(0) >= 22000 {
        product = product.replace("Windows 10", "Windows 11");
    }
    let ubr = dword(&k, "UBR");
    format!(
        "{product}{} (build {build}{}), {}",
        display.map(|d| format!(" {d}")).unwrap_or_default(),
        ubr.map(|u| format!(".{u}")).unwrap_or_default(),
        if cfg!(target_pointer_width = "64") { "64-bit" } else { "32-bit" }
    )
}

fn dword(k: &Key, name: &str) -> Option<u32> {
    k.get_dword(name)
}

fn processor() -> String {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(0);
    let name = Key::open(HKEY_LOCAL_MACHINE, r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", false)
        .and_then(|k| k.get("ProcessorNameString"))
        .map(|s| s.split_whitespace().collect::<Vec<_>>().join(" "))
        .unwrap_or_default();
    if name.is_empty() { format!("{threads} threads") } else { format!("{name}, {threads} threads") }
}

fn graphics() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for i in 0..16 {
        let mut dd: DISPLAY_DEVICEW = unsafe { std::mem::zeroed() };
        dd.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
        if unsafe { EnumDisplayDevicesW(std::ptr::null(), i, &mut dd, 0) } == 0 {
            break;
        }
        let name = from_wide(&dd.DeviceString);
        if !name.is_empty() && !out.contains(&name) && dd.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP != 0 {
            out.push(name);
        }
    }
    out
}

fn screens() -> Vec<String> {
    let mut out = Vec::new();
    for i in 0..16 {
        let mut dd: DISPLAY_DEVICEW = unsafe { std::mem::zeroed() };
        dd.cb = std::mem::size_of::<DISPLAY_DEVICEW>() as u32;
        if unsafe { EnumDisplayDevicesW(std::ptr::null(), i, &mut dd, 0) } == 0 {
            break;
        }
        if dd.StateFlags & DISPLAY_DEVICE_ATTACHED_TO_DESKTOP == 0 {
            continue;
        }
        let mut dm: DEVMODEW = unsafe { std::mem::zeroed() };
        dm.dmSize = std::mem::size_of::<DEVMODEW>() as u16;
        if unsafe { EnumDisplaySettingsW(dd.DeviceName.as_ptr(), ENUM_CURRENT_SETTINGS, &mut dm) } != 0 {
            out.push(format!(
                "{}x{} at {} Hz{}",
                dm.dmPelsWidth,
                dm.dmPelsHeight,
                dm.dmDisplayFrequency,
                if dd.StateFlags & DISPLAY_DEVICE_PRIMARY_DEVICE != 0 { " (main)" } else { "" }
            ));
        }
    }
    out
}

// ---------------------------------------------------------------- nothing personal

pub struct Scrubber {
    known: Vec<(String, String)>,
    names: Vec<String>,
}

impl Scrubber {
    pub fn new(known: &[(PathBuf, String)]) -> Scrubber {
        let mut k: Vec<(String, String)> = Vec::new();
        for (p, name) in known {
            for form in [p.clone(), util::long_path(p)] {
                let s = form.to_string_lossy().trim_end_matches('\\').to_string();
                if s.len() > 3 && !k.iter().any(|(x, _)| x.eq_ignore_ascii_case(&s)) {
                    k.push((s, name.clone()));
                }
            }
        }
        k.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
        let (user, pc) = util::user_and_pc();
        let names = [user, pc].into_iter().filter(|n| n.chars().count() >= 3).collect();
        Scrubber { known: k, names }
    }

    /// Tests: fixed names.
    pub fn with_names(known: &[(PathBuf, String)], names: &[&str]) -> Scrubber {
        let mut s = Scrubber::new(known);
        s.names = names.iter().map(|n| n.to_string()).collect();
        s
    }

    /// FastViewer's own folders keep their place under a short name; any other drive or network path becomes
    /// "<file .mp4>" / "<folder>"; a 'quoted name.ext' becomes '<file .ext>'; the user's and PC's names "<name>".
    pub fn scrub(&self, text: &str) -> String {
        let mut t = text.to_string();
        for (path, name) in &self.known {
            t = replace_ci(&t, path, name);
        }
        t = hide_paths(&t);
        t = hide_quoted(&t);
        t = hide_jammed(&t);
        for n in &self.names {
            t = replace_word_ci(&t, n, "<name>");
        }
        t
    }
}

fn replace_ci(t: &str, what: &str, with: &str) -> String {
    if what.is_empty() {
        return t.to_string();
    }
    let lt = t.to_lowercase();
    let lw = what.to_lowercase();
    if lt.len() != t.len() || lw.len() != what.len() {
        return t.replace(what, with); // (case folding changed byte lengths: exact match only)
    }
    let mut out = String::new();
    let mut i = 0;
    while let Some(p) = lt[i..].find(&lw) {
        out.push_str(&t[i..i + p]);
        out.push_str(with);
        i += p + lw.len();
    }
    out.push_str(&t[i..]);
    out
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric()
}

fn replace_word_ci(t: &str, what: &str, with: &str) -> String {
    let lt = t.to_lowercase();
    let lw = what.to_lowercase();
    if lt.len() != t.len() || lw.is_empty() {
        return t.to_string();
    }
    let mut out = String::new();
    let mut i = 0;
    let mut from = 0;
    while let Some(p) = lt[from..].find(&lw) {
        let s = from + p;
        let e = s + lw.len();
        let before = t[..s].chars().next_back().is_none_or(|c| !is_word(c));
        let after = t[e..].chars().next().is_none_or(|c| !is_word(c));
        if before && after {
            out.push_str(&t[i..s]);
            out.push_str(with);
            i = e;
        }
        from = e;
    }
    out.push_str(&t[i..]);
    out
}

/// "video jammed: holiday.mp4 at 3.10 s" -> "video jammed: <file .mp4> at 3.10 s": the betas up to beta.7 wrote the
/// bare name into this line (P3); from 2.0.0 on only the kind is written.
fn hide_jammed(t: &str) -> String {
    const HEAD: &str = "video jammed: ";
    let mut out = String::new();
    for l in t.split_inclusive('\n') {
        let cut = l.find(HEAD).map(|a| a + HEAD.len()).and_then(|a| l.rfind(" s (no picture").and_then(|e| l.get(a..e).and_then(|x| x.rfind(" at "))).map(|b| (a, a + b)));
        match cut {
            Some((a, b)) if !l[a..b].starts_with('<') => {
                let ext = l[a..b].rsplit_once('.').map(|(_, e)| e).filter(|e| e.len() <= 5 && e.chars().all(|c| c.is_ascii_alphanumeric()));
                out.push_str(&l[..a]);
                out.push_str(&ext.map(|e| format!("<file .{e}>")).unwrap_or("<file>".into()));
                out.push_str(&l[b..]);
            }
            _ => out.push_str(l),
        }
    }
    out
}

const PATH_STOP: &[char] = &['\r', '\n', '\'', '"', '<', '>', '|', '*', '?'];

/// "C:\Users\x\Videos\holiday clip.mp4 failed" -> "<file .mp4> failed"; also \\server\share\... paths.
fn hide_paths(t: &str) -> String {
    let b: Vec<char> = t.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        let drive = i + 2 < b.len() && b[i].is_ascii_alphabetic() && b[i + 1] == ':' && b[i + 2] == '\\' && (i == 0 || !b[i - 1].is_alphanumeric());
        let unc = i + 2 < b.len() && b[i] == '\\' && b[i + 1] == '\\' && (b[i + 2].is_alphanumeric());
        if drive || unc {
            let mut j = i;
            while j < b.len() && !PATH_STOP.contains(&b[j]) {
                j += 1;
            }
            let path: String = b[i..j].iter().collect();
            // A path ends where a sentence carries on: keep ": text" or ", text" after a file name with an extension.
            let (taken, rest) = split_path(&path);
            out.push_str(&hidden(taken));
            out.push_str(rest);
            i = j;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}

/// Splits "C:\a\b c.mp4: could not open" into the path and what follows it (a path with spaces can't be told from
/// words after it in general; a ':' / ',' / ';' / ')' after a dotted name ends it).
fn split_path(p: &str) -> (&str, &str) {
    // The first ".ext" (2-5 letters/digits) that a space, punctuation or the end follows ends a file's path.
    let b = p.as_bytes();
    for (i, &c) in b.iter().enumerate() {
        if c != b'.' || i == 0 || b[i - 1] == b'\\' {
            continue;
        }
        let k = b[i + 1..].iter().take_while(|x| x.is_ascii_alphanumeric()).count();
        let next = b.get(i + 1 + k).copied();
        if (2..=5).contains(&k) && next.is_none_or(|n| matches!(n, b' ' | b'\t' | b':' | b',' | b';' | b')' | b']')) {
            let end = i + 1 + k;
            return (&p[..end], &p[end..]);
        }
    }
    // A folder: up to ", " / ": " / "; " if there is one, else all of it.
    let cut = [": ", ", ", "; ", " ("].iter().filter_map(|s| p.find(s)).min().unwrap_or(p.len());
    let t = p[..cut].trim_end_matches([' ', '.', ',', ';', ')', ':']);
    (t, &p[t.len()..])
}

fn hidden(path: &str) -> String {
    let last = path.trim_end_matches([' ', '.', ',', ';', ')', '\\']).rsplit('\\').next().unwrap_or("");
    if let Some(dot) = last.rfind('.') {
        let ext = &last[dot + 1..];
        if (2..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()) {
            return format!("<file .{}>", ext.to_ascii_lowercase());
        }
    }
    "<folder>".into()
}

/// 'holiday clip.mp4' -> '<file .mp4>'
fn hide_quoted(t: &str) -> String {
    let mut out = String::new();
    let mut rest = t;
    while let Some(s) = rest.find('\'') {
        out.push_str(&rest[..s]);
        let after = &rest[s + 1..];
        match after.find('\'') {
            Some(e) if e > 0 && e <= 200 && !after[..e].contains(['\n', '\\', '/']) => {
                let inner = &after[..e];
                let ext = inner.rsplit_once('.').map(|(_, x)| x).filter(|x| (2..=5).contains(&x.len()) && x.chars().all(|c| c.is_ascii_alphanumeric()));
                if let (Some(x), true) = (ext, inner.contains('.')) {
                    out.push_str(&format!("'<file .{}>'", x.to_ascii_lowercase()));
                } else {
                    out.push('\'');
                    out.push_str(inner);
                    out.push('\'');
                }
                rest = &after[e + 1..];
            }
            _ => {
                out.push('\'');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

// ---------------------------------------------------------------- the report

pub fn build_report(all: &[Entry], info: &SysInfo, version: &str, now: &str, scrub: &Scrubber) -> String {
    let now_s = util::stamp_seconds(now).unwrap_or(0);
    let recent: Vec<&Entry> = all.iter().filter(|e| within_days(&e.when, now_s, 30)).collect();
    // Same error = same first line (numbers left out) from the same place.
    let mut groups: Vec<Vec<&Entry>> = Vec::new();
    for e in &recent {
        let sig = signature(&e.text, scrub);
        match groups.iter_mut().find(|g| signature(&g[0].text, scrub) == sig) {
            Some(g) => g.push(e),
            None => groups.push(vec![e]),
        }
    }
    groups.sort_by(|a, b| b.last().unwrap().when.cmp(&a.last().unwrap().when));

    let mut head = String::new();
    head += "FastViewer error report\n";
    head += &format!("FastViewer {version} ({})\n", if cfg!(target_pointer_width = "64") { "64-bit" } else { "32-bit" });
    head += &format!("{}\n", info.windows);
    head += &format!("Processor: {}\n", info.processor);
    if !info.graphics.is_empty() {
        head += &format!("Graphics: {}\n", info.graphics.join("; "));
    }
    if !info.screens.is_empty() {
        head += &format!("Screen{}: {}\n", if info.screens.len() == 1 { "" } else { "s" }, info.screens.join("; "));
    }
    head += &format!("Report made {}\n", &now[..now.len().min(16)]);
    let fence = |s: &str| format!("```\n{}\n```", scrub.scrub(s).trim_end());
    if groups.is_empty() {
        head += &if all.is_empty() { "No errors written.\n".to_string() } else { format!("No errors in the last 30 days ({} before).\n", all.len()) };
        return fence(&head);
    }
    head += &format!(
        "{} error{} in the last 30 days{}, newest first:\n",
        recent.len(),
        if recent.len() == 1 { "" } else { "s" },
        if groups.len() > 1 { format!(", {} different ones", groups.len()) } else { String::new() }
    );
    let (mut frames, mut most) = (8usize, 5usize);
    loop {
        let mut s = head.clone();
        let shown = most.min(groups.len());
        for g in groups.iter().take(shown) {
            let last = g.last().unwrap();
            s += "\n";
            s += &format!(
                "-- {}, {}, {}{}\n",
                last.when,
                last.version,
                if last.closed { "FastViewer closed" } else { "kept running" },
                if g.len() > 1 { format!(" ({} times since {})", g.len(), &g[0].when[5..16]) } else { String::new() }
            );
            for l in short(&last.text, frames) {
                s += &l;
                s += "\n";
            }
        }
        if shown < groups.len() {
            s += &format!("\n({} older ones left out)\n", groups.len() - shown);
        }
        let text = fence(&s);
        if text.chars().count() <= MOST_CHARS {
            return text;
        }
        if frames > 3 {
            frames -= 1;
        } else if most > 1 {
            most -= 1;
        } else {
            let cut: String = text.chars().take(MOST_CHARS - 8).collect();
            return format!("{cut}\n...```");
        }
    }
}

/// The message lines and at most `frames` lines of where it happened ("at ..."), FastViewer's own first.
fn short(text: &str, frames: usize) -> Vec<String> {
    let lines: Vec<&str> = text.lines().map(|l| l.trim_end()).filter(|l| !l.is_empty()).collect();
    let is_at = |l: &str| l.trim_start().starts_with("at ");
    let mut out: Vec<String> = lines.iter().filter(|l| !is_at(l)).take(6).map(|l| cut(l, 300)).collect();
    let at: Vec<&str> = lines.iter().copied().filter(|l| is_at(l)).collect();
    let own = |l: &str| l.contains("FastViewer");
    let mut keep: Vec<&str> = Vec::new();
    for l in at.iter().filter(|l| own(l)) {
        if keep.len() >= frames {
            break;
        }
        keep.push(l);
    }
    for l in &at {
        if keep.len() >= frames.min(3) {
            break;
        }
        if !keep.contains(l) {
            keep.push(l);
        }
    }
    out.extend(at.iter().filter(|l| keep.contains(l)).map(|l| format!("   {}", cut(l.trim(), 200))));
    out
}

fn cut(s: &str, n: usize) -> String {
    if s.chars().count() > n { format!("{}...", s.chars().take(n).collect::<String>()) } else { s.to_string() }
}

fn signature(text: &str, scrub: &Scrubber) -> String {
    let first = text.lines().next().unwrap_or("");
    let first: String = scrub.scrub(first).chars().map(|c| if c.is_ascii_digit() { '#' } else { c }).collect();
    let place = text.lines().find(|l| l.trim_start().starts_with("at ") && l.contains("FastViewer")).unwrap_or("").trim();
    format!("{first}|{place}")
}

// ---------------------------------------------------------------- panics and crashes

fn install_panic_hook() {
    std::panic::set_hook(Box::new(|info| panic_hook(info)));
}

/// Rust's own panic machinery between the panic and this hook (rust_panic_with_hook, __rust_end_short_backtrace,
/// begin_panic_handler's closure, panic_fmt): skipped so the first frame shown is FastViewer's own code.
const PANIC_FRAMES: u32 = 4;

#[inline(never)]
fn panic_hook(info: &std::panic::PanicHookInfo<'_>) {
    {
        let msg = if let Some(s) = info.payload().downcast_ref::<&str>() {
            s.to_string()
        } else if let Some(s) = info.payload().downcast_ref::<String>() {
            s.clone()
        } else {
            "panic".into()
        };
        let place = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
        let thread = std::thread::current().name().unwrap_or("unnamed").to_string();
        let mut text = format!("Panic: {msg}\n   where: {place} (thread {thread})\n");
        for f in stack(2 + PANIC_FRAMES) {
            text += &format!("   at {f}\n");
        }
        if WRITING.fetch_add(1, Ordering::SeqCst) == 0 {
            if let Some(log) = LOG.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                log.closed(&text);
            }
        }
        eprintln!("{text}");
    }
}

unsafe extern "system" fn crash_filter(p: *const EXCEPTION_POINTERS) -> i32 {
    if WRITING.fetch_add(1, Ordering::SeqCst) == 0 {
        let (code, addr, info) = unsafe {
            let r = &*(*p).ExceptionRecord;
            (r.ExceptionCode, r.ExceptionAddress as usize, if r.NumberParameters >= 2 { Some((r.ExceptionInformation[0], r.ExceptionInformation[1])) } else { None })
        };
        let what = match code {
            0xC000_0005 => match info {
                Some((0, a)) => format!("Access violation reading address {a:#x}"),
                Some((1, a)) => format!("Access violation writing address {a:#x}"),
                Some((8, a)) => format!("Access violation running address {a:#x}"),
                _ => "Access violation".into(),
            },
            0xC000_00FD => "Stack overflow".into(),
            0xC000_001D => "Illegal instruction".into(),
            0xC000_0094 => "Integer division by zero".into(),
            0xC000_0409 => "Stack buffer overrun (fast fail)".into(),
            0x8000_0003 => "Breakpoint".into(),
            c => format!("Exception {c:#010x}"),
        };
        let mut text = format!("Crash: {what}\n   at {}\n", module_offset(addr));
        let own = module_offset(crash_filter as *const () as usize).split('+').next().unwrap_or("").to_string();
        for f in stack(2).into_iter().skip_while(|f| !f.starts_with(&own)) {
            text += &format!("   at {f}\n");
        }
        if let Ok(g) = LOG.try_lock() {
            if let Some(log) = g.as_ref() {
                log.closed(&text);
            }
        }
    }
    0 // EXCEPTION_CONTINUE_SEARCH: Windows' own crash handling goes on as usual
}

/// The calling thread's stack as "FastViewer2.exe+0x1234" lines (skipping `skip` frames of this code).
#[inline(never)]
pub fn stack(skip: u32) -> Vec<String> {
    let mut frames = [std::ptr::null_mut(); 48];
    let n = unsafe { RtlCaptureStackBackTrace(skip, frames.len() as u32, frames.as_mut_ptr(), std::ptr::null_mut()) } as usize;
    frames[..n].iter().map(|&a| module_offset(a as usize)).collect()
}

/// "FastViewer2.exe+0x1a2b3c" for an address (or the address alone).
pub fn module_offset(addr: usize) -> String {
    unsafe {
        let mut m: HANDLE = std::ptr::null_mut();
        if GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT, addr as PCWSTR, &mut m) != 0 {
            let mut buf = [0u16; 512];
            let n = GetModuleFileNameW(m, buf.as_mut_ptr(), buf.len() as u32) as usize;
            let path = String::from_utf16_lossy(&buf[..n]);
            let name = path.rsplit('\\').next().unwrap_or(&path).to_string();
            return format!("{name}+{:#x}", addr - m as usize);
        }
    }
    format!("{addr:#x}")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn scrubbing() {
        let s = Scrubber::with_names(&[(PathBuf::from(r"C:\Users\Bob Smith\AppData\Local\FastViewer2"), "%LOCALAPPDATA%\\FastViewer2".into())], &["Bob Smith", "DESKTOP-ABC"]);
        let t = s.scrub(r"couldn't open C:\Users\Bob Smith\Videos\holiday clip.mp4: no access; log at C:\Users\Bob Smith\AppData\Local\FastViewer2\x.txt on DESKTOP-ABC by bob smith");
        assert_eq!(t, "couldn't open <file .mp4>: no access; log at %LOCALAPPDATA%\\FastViewer2\\x.txt on <name> by <name>");
        assert_eq!(s.scrub(r"see \\nas\share\films\a.mkv now"), "see <file .mkv> now");
        assert_eq!(s.scrub("file 'secret plan.docx' gone"), "file '<file .docx>' gone");
        assert_eq!(s.scrub(r"folder D:\Private Stuff"), "folder <folder>");
        assert_eq!(s.scrub("src\\viewer.rs:123:5"), "src\\viewer.rs:123:5");
    }
    #[test]
    fn entries() {
        let t = "2026-11-30 14:05:09 FastViewer 2.0.0 (kept running)\r\nboom\r\n   at x\r\n\r\n2026-11-30 15:00:00 FastViewer 2.0.0 (closed)\r\nPanic: y\r\n\r\n";
        let e = parse_entries(t);
        assert_eq!(e.len(), 2);
        assert!(!e[0].closed && e[1].closed);
        assert_eq!(e[0].text, "boom\n   at x");
        assert_eq!(day_words("2026-11-30 14:05:09"), "30 Nov at 14:05");
    }
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
// ============================================================================================================
#[cfg(test)]
mod s1_report {
    use super::*;

    /// P2 end to end: written as viewer_video.rs:1360-1362 writes it, read as system.rs:1159 reads it at every start.
    /// Should: no panic for any name. Now: half of the Cyrillic names and nearly every Chinese / Japanese one panic.
    #[test]
    fn s1_p2_start_after_a_jam() {
        let dir = std::env::temp_dir().join("fv-review2").join(format!("s1-p2-{}", util::random_hex()));
        let mut bad = Vec::new();
        for (i, name) in ["holiday.mp4", "Отпуск.mp4", "Звёздный путь.mkv", "01 Отпуск.mp4", "旅行の動画.mp4", "Café.mp4", "Één dag.mp4"].iter().enumerate() {
            let log = ErrorLog::at(dir.join(format!("{i}")).join("errors.txt"), "2.0.0");
            log.kept_running(&format!("video jammed: {name} at 12.30 s (no picture for 3 s): a new player, repair 1"));
            let ok = std::panic::catch_unwind(|| log.closed_last_time().is_none()).is_ok();
            println!("{name}: {}", if ok { "fine" } else { "PANIC" });
            if !ok {
                bad.push(*name);
            }
        }
        assert!(bad.is_empty(), "FastViewer would close at every start after a jam in: {bad:?}");
    }

    /// P3: the same line in the report the user pastes in public.
    #[test]
    fn s1_p3_the_report_leaves_the_name_out() {
        let e = Entry { when: "2026-12-27 14:05:09".into(), version: "2.0.0".into(), closed: false, text: "video jammed: secret plan.mp4 at 1.00 s (no picture for 3 s): a new player, repair 1".into() };
        let t = build_report(&[e], &SysInfo::default(), "2.0.0", "2026-12-27 15:00:00", &Scrubber::with_names(&[], &[]));
        println!("{t}");
        assert!(!t.contains("secret"));
    }
}

// ============================================================================================================
