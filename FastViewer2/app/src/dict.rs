// The word dictionary and the whole line's translation (1.34's WordBook and LineTranslator). Everything here blocks:
// it is called from threads of its own, never from a window's.
//
// fvdict.exe (the Dictionary add-on) runs hidden next to us, one question a line, one answer a line, kept for every
// window until FastViewer closes. The line is translated on this PC (the English translation add-on: Hy-MT2 in
// llama-server, one line at a time, stopped after 3 minutes without a card) or by Yandex Translate with the user's
// own key, only when they chose that.
use crate::json::{J, obj};
use fvcaptions::{AddonId, Addons, translate::LineServer};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::io::{AsHandle, AsRawHandle, OwnedHandle};
use std::process::{Child, ChildStdin, ChildStdout, Stdio};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

// ---------------------------------------------------------------- fvdict

struct Dict {
    child: Child,
    to: ChildStdin,
    from: BufReader<ChildStdout>,
    dir: std::path::PathBuf,
}
impl Drop for Dict {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

static DICT: Mutex<Option<Dict>> = Mutex::new(None);
/// Tests: how often fvdict was started.
pub static STARTED: AtomicU32 = AtomicU32::new(0);

/// The two helpers can be ended at any moment, also while a thread waits for their answer: their process handles are
/// kept apart from the locks those threads hold, and the count of stops tells such a thread not to start it again.
static DICT_PROC: Mutex<Option<OwnedHandle>> = Mutex::new(None);
static DICT_STOPS: AtomicU32 = AtomicU32::new(0);
/// How long one question may take.
const ANSWER_IN: Duration = Duration::from_secs(10);

fn end_process(h: &OwnedHandle) {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::System::Threading::{TerminateProcess, WaitForSingleObject};
    unsafe {
        let _ = TerminateProcess(HANDLE(h.as_raw_handle() as _), 1);
        WaitForSingleObject(HANDLE(h.as_raw_handle() as _), 1000);
    }
}
fn end_kept(p: &Mutex<Option<OwnedHandle>>) {
    let h = lock(p).take();
    if let Some(h) = h {
        end_process(&h);
    }
}
/// Keeps the handle of a program just started; ends it again at once if a stop came in between.
fn keep_process(child: &Child, p: &Mutex<Option<OwnedHandle>>, stops: &AtomicU32, before: u32) {
    *lock(p) = child.as_handle().try_clone_to_owned().ok();
    if stops.load(Ordering::SeqCst) != before {
        end_kept(p);
    }
}

fn start(addons: &Addons) -> Result<Dict, String> {
    let exe = addons.file(AddonId::Dictionary, "fvdict.exe");
    let args = ["--db".to_string(), addons.file(AddonId::Dictionary, "dict.db").to_string_lossy().into_owned()];
    let mut cmd = fvcaptions::proc::command(&exe, &args, false);
    cmd.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    fvcaptions::proc::keep_with_us(&child);
    let (to, from) = (child.stdin.take(), child.stdout.take());
    let (Some(to), Some(from)) = (to, from) else {
        let _ = child.kill();
        return Err("no pipes".into());
    };
    STARTED.fetch_add(1, Ordering::Relaxed);
    Ok(Dict { child, to, from: BufReader::new(from), dir: addons.dir(AddonId::Dictionary) })
}

/// One question, one answer; None when there is no answer (not installed, or it failed twice).
pub fn ask(addons: &Addons, question: &J) -> Option<J> {
    let line = question.write() + "\n";
    let stops = DICT_STOPS.load(Ordering::SeqCst);
    let mut g = lock(&DICT);
    for _ in 0..2 {
        if DICT_STOPS.load(Ordering::SeqCst) != stops {
            *g = None;
            return None;
        }
        if !addons.installed(AddonId::Dictionary) {
            return None;
        }
        let ok = g.as_mut().is_some_and(|d| d.dir == addons.dir(AddonId::Dictionary) && matches!(d.child.try_wait(), Ok(None)));
        if !ok {
            *g = None;
            match start(addons) {
                Ok(d) => {
                    keep_process(&d.child, &DICT_PROC, &DICT_STOPS, stops);
                    *g = Some(d);
                }
                Err(e) => {
                    crate::util::log(&format!("dictionary: didn't start: {e}"));
                    continue;
                }
            }
        }
        let d = g.as_mut().unwrap();
        let mut answer = String::new();
        // (a helper that hangs is ended, so its answer ends too)
        let (done, wait) = std::sync::mpsc::channel::<()>();
        if let Ok(h) = d.child.as_handle().try_clone_to_owned() {
            let _ = std::thread::Builder::new().name("dictionary watch".into()).spawn(move || {
                if wait.recv_timeout(ANSWER_IN) == Err(std::sync::mpsc::RecvTimeoutError::Timeout) {
                    crate::util::log("dictionary: no answer in time");
                    end_process(&h);
                }
            });
        }
        let r = d.to.write_all(line.as_bytes()).and_then(|_| d.to.flush()).and_then(|_| d.from.read_line(&mut answer));
        drop(done);
        match r {
            Ok(n) if n > 0 => {
                if let Some(j) = J::parse(&answer) {
                    return Some(j);
                }
                crate::util::log("dictionary: an answer that couldn't be read");
            }
            Ok(_) => crate::util::log("dictionary: it ended"),
            Err(e) => crate::util::log(&format!("dictionary: {e}")),
        }
        *g = None;
    }
    None
}

/// `line` + `n`: the subtitle line and which word of it was clicked, so fvdict can read the sentence; `line_tr`: the
/// line in the card's language, so it can mark the meaning that fits.
pub fn lookup(addons: &Addons, word: &str, to: &str, line: &str, n: Option<usize>, line_tr: Option<&str>) -> Option<J> {
    let mut q = obj(vec![("op", "lookup".into()), ("word", word.into()), ("lang", "auto".into()), ("to", to.into())]);
    if !line.is_empty() {
        q.set("line", line.into());
        if let Some(n) = n {
            q.set("n", J::Num(n as f64));
        }
    }
    if let Some(tr) = line_tr.filter(|t| !t.is_empty()) {
        q.set("lineTr", tr.into());
    }
    ask(addons, &q)
}

pub fn forms(addons: &Addons, lemma: &str, lang: &str) -> Vec<String> {
    ask(addons, &obj(vec![("op", "forms".into()), ("word", lemma.into()), ("lang", lang.into())])).map(|a| a.strings("forms")).unwrap_or_default()
}

/// Its files can't be removed or replaced while it runs.
/// (Never waits for a thread that is asking: its answer ends with the program.)
pub fn stop() {
    DICT_STOPS.fetch_add(1, Ordering::SeqCst);
    end_kept(&DICT_PROC);
    if let Ok(mut g) = DICT.try_lock() {
        *g = None;
    }
}

// ---------------------------------------------------------------- the whole line

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Engine {
    Pc,
    Yandex,
}

static DONE: Mutex<Option<HashMap<(bool, String, String), String>>> = Mutex::new(None);

/// A line translated before (this run).
pub fn cached(e: Engine, to: &str, text: &str) -> Option<String> {
    lock(&DONE).as_ref()?.get(&(e == Engine::Yandex, to.to_string(), text.to_string())).cloned()
}

/// Forgets one (Settings' Check asks Yandex anew).
pub fn forget_line(e: Engine, to: &str, text: &str) {
    if let Some(m) = lock(&DONE).as_mut() {
        m.remove(&(e == Engine::Yandex, to.to_string(), text.to_string()));
    }
}

fn keep(e: Engine, to: &str, text: &str, tr: &str) {
    let mut g = lock(&DONE);
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 500 {
        m.clear();
    }
    m.insert((e == Engine::Yandex, to.to_string(), text.to_string()), tr.to_string());
}

struct Running {
    server: Arc<LineServer>,
    used: Instant,
}
static SERVER: Mutex<Option<Running>> = Mutex::new(None);
/// Held while the translator loads (up to minutes on a slow PC), so SERVER never is.
static STARTING: Mutex<()> = Mutex::new(());
static LINE_PROC: Mutex<Option<OwnedHandle>> = Mutex::new(None);
static LINE_STOPS: AtomicU32 = AtomicU32::new(0);

fn running() -> Option<Arc<LineServer>> {
    let mut g = lock(&SERVER);
    let r = g.as_mut().filter(|r| r.server.alive())?;
    r.used = Instant::now();
    Some(r.server.clone())
}
/// Tests: how often the translator was started; `--line-idle <seconds>` = how long it stays without a card.
pub static LINE_STARTED: AtomicU32 = AtomicU32::new(0);

fn idle_seconds() -> f64 {
    crate::util::arg("--line-idle").and_then(|v| v.parse().ok()).unwrap_or(180.0)
}

/// The line on this PC. The first one waits for the translator to load (a few seconds).
pub fn on_this_pc(addons: &Addons, text: &str, to: &str) -> Result<String, String> {
    if let Some(t) = cached(Engine::Pc, to, text) {
        return Ok(t);
    }
    let stops = LINE_STOPS.load(Ordering::SeqCst);
    let stopped = || LINE_STOPS.load(Ordering::SeqCst) != stops;
    let server = match running() {
        Some(s) => s,
        None => {
            let _one = lock(&STARTING);
            if stopped() {
                return Err(fvcaptions::CANCELLED.into());
            }
            match running() {
                Some(s) => s,
                None => start_translator(addons, stops)?,
            }
        }
    };
    let name = match to {
        "nl" => "Dutch",
        "ru" => "Russian",
        _ => "English",
    };
    let tr = server.ask(text, name)?;
    if let Some(r) = lock(&SERVER).as_mut() {
        r.used = Instant::now();
    }
    keep(Engine::Pc, to, text, &tr);
    Ok(tr)
}

/// Loads the translator (the caller holds STARTING): the graphics card if it is good enough, else the processor.
fn start_translator(addons: &Addons, stops: u32) -> Result<Arc<LineServer>, String> {
    let stopped = || LINE_STOPS.load(Ordering::SeqCst) != stops;
    let gpu = match crate::util::arg("--captions-device").as_deref() {
        Some("gpu") => true,
        Some("cpu") => false,
        _ => fvcaptions::addons::gpu().level >= 2,
    };
    let started = |c: &Child| keep_process(c, &LINE_PROC, &LINE_STOPS, stops);
    let s = match LineServer::start(addons, gpu, &started) {
        Err(_) if gpu && !stopped() => LineServer::start(addons, false, &started)?,
        r => r?,
    };
    let server = Arc::new(s);
    {
        let mut g = lock(&SERVER);
        if stopped() {
            return Err(fvcaptions::CANCELLED.into());
        }
        *g = Some(Running { server: server.clone(), used: Instant::now() });
    }
    LINE_STARTED.fetch_add(1, Ordering::Relaxed);
    let _ = std::thread::Builder::new().name("translator idle".into()).spawn(|| {
        loop {
            let idle = idle_seconds();
            std::thread::sleep(Duration::from_secs_f64((idle / 6.0).clamp(0.2, 15.0)));
            let mut g = lock(&SERVER);
            match g.as_ref() {
                // (a line still being translated holds the server too: Arc)
                Some(r) if r.used.elapsed().as_secs_f64() >= idle && Arc::strong_count(&r.server) == 1 => {
                    *g = None;
                    crate::util::log("line translator: stopped (not used for a while)");
                    return;
                }
                Some(_) => {}
                None => return,
            }
        }
    });
    Ok(server)
}

/// Its files can't be removed while it runs; and at the end. (Also while it loads or translates: nothing waits for it.)
pub fn stop_translator() {
    LINE_STOPS.fetch_add(1, Ordering::SeqCst);
    end_kept(&LINE_PROC);
    *lock(&SERVER) = None;
}

pub fn translator_running() -> bool {
    lock(&SERVER).as_ref().is_some_and(|r| r.server.alive())
}

/// Yandex Translate (Yandex Cloud, API v2) with the user's own API key: sends this one line. The error is a message
/// for the card.
pub fn yandex(text: &str, from: &str, to: &str, key: &str) -> Result<String, String> {
    if let Some(t) = cached(Engine::Yandex, to, text) {
        return Ok(t);
    }
    let body = obj(vec![("sourceLanguageCode", from.into()), ("targetLanguageCode", to.into()), ("texts", J::Arr(vec![text.into()])), ("format", "PLAIN_TEXT".into())]).write();
    // tests: `--yandex-url http://127.0.0.1:<port>/`; a test without it asks nobody
    let url = match crate::util::arg("--yandex-url") {
        Some(u) => u,
        None if crate::util::arg("--test").is_some() || crate::shell::sandbox() => return Err(fvlang::t("words.yandexNoNet").into()),
        None => "https://translate.api.cloud.yandex.net/translate/v2/translate".into(),
    };
    let (code, answer) = crate::addon_dl::http_post(&url, &[("Content-Type", "application/json"), ("Authorization", &format!("Api-Key {key}"))], body.as_bytes(), 15000).map_err(|e| {
        crate::util::log(&format!("yandex: {e}"));
        fvlang::t("words.yandexNoNet").to_string()
    })?;
    match code {
        200 => {}
        401 | 403 => return Err(fvlang::t("words.yandexKeyRefused").into()),
        429 => return Err(fvlang::t("words.yandexTooMany").into()),
        n => return Err(fvlang::tf("words.yandexAnswered", &[("code", &n.to_string())])),
    }
    let tr = J::parse(&String::from_utf8_lossy(&answer)).and_then(|j| j.list("translations").first().and_then(|t| t.str("text")));
    let tr = tr.ok_or_else(|| fvlang::t("words.yandexNothing").to_string())?.trim().to_string();
    keep(Engine::Yandex, to, text, &tr);
    Ok(tr)
}

// ---------------------------------------------------------------- the key in settings.ini

/// The key is kept in settings.ini encrypted for this Windows user only (DPAPI), 1.34's way: both can read it.
const ENTROPY: &[u8] = b"FastViewer Yandex key";

fn dpapi(data: &[u8], hide: bool) -> Option<Vec<u8>> {
    use windows::Win32::Foundation::{HLOCAL, LocalFree};
    use windows::Win32::Security::Cryptography::*;
    let blob = |b: &[u8]| CRYPT_INTEGER_BLOB { cbData: b.len() as u32, pbData: b.as_ptr() as *mut u8 };
    let (i, e) = (blob(data), blob(ENTROPY));
    let mut o = CRYPT_INTEGER_BLOB::default();
    unsafe {
        let r = if hide { CryptProtectData(&i, windows::core::PCWSTR::null(), Some(&e), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut o) } else { CryptUnprotectData(&i, None, Some(&e), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut o) };
        r.ok()?;
        let v = std::slice::from_raw_parts(o.pbData, o.cbData as usize).to_vec();
        let _ = LocalFree(Some(HLOCAL(o.pbData as _)));
        Some(v)
    }
}

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

fn to_base64(b: &[u8]) -> String {
    let mut s = String::new();
    for c in b.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for k in 0..4 {
            s.push(if k <= c.len() { B64[(n >> (18 - 6 * k) & 63) as usize] as char } else { '=' });
        }
    }
    s
}

fn from_base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let (mut n, mut bits) = (0u32, 0);
    for c in s.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=') {
        n = n << 6 | B64.iter().position(|x| *x == c)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((n >> bits) as u8);
            n &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// The key as settings.ini keeps it ("" when Windows refuses).
pub fn protect(key: &str) -> String {
    if key.is_empty() { String::new() } else { dpapi(key.as_bytes(), true).map(|b| to_base64(&b)).unwrap_or_default() }
}

pub fn unprotect(stored: &str) -> String {
    if stored.is_empty() {
        return String::new();
    }
    from_base64(stored).filter(|b| !b.is_empty()).and_then(|b| dpapi(&b, false)).and_then(|b| String::from_utf8(b).ok()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_both_ways() {
        for t in ["", "a", "ab", "abc", "abcd", "FastViewer Yandex key"] {
            assert_eq!(from_base64(&to_base64(t.as_bytes())).unwrap(), t.as_bytes());
        }
        assert_eq!(to_base64(b"ab"), "YWI=");
        assert!(from_base64("a*b").is_none());
    }

    #[test]
    fn the_key_comes_back() {
        let p = protect("not-a-real-key-0123");
        assert!(!p.is_empty() && !p.contains("real"));
        assert_eq!(unprotect(&p), "not-a-real-key-0123");
        assert_eq!(unprotect("rubbish"), "");
        assert_eq!(protect(""), "");
    }
}
