// English translation of subtitle lines (1.x's Translate.cs): Hy-MT2-1.8B run by llama.cpp's llama-server.exe from
// 1.x's add-on folder, hidden, on 127.0.0.1 at a free port (--offline, --no-webui), tied to this process. Graphics
// card (-ngl 99, 8 lines at once) when the card verdict is 2, else the processor (-ngl 0 -dev none, 4 at once, half
// the logical processors, below-normal priority); a card that fails, at the start or halfway, hands over to the
// processor. One line per request with Hy-MT2's own prompt, greedy, cache_prompt; Clean() as 1.x.
use crate::addons::{AddonId, Addons};
use crate::proc;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::process::{Child, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Device {
    /// The graphics card when it's good enough (1.x's rule), else the processor.
    Auto,
    Gpu,
    Cpu,
}

struct Server {
    child: Child,
    port: u16,
    slots: usize,
    said: Arc<Mutex<Vec<String>>>,
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn start(addons: &Addons, gpu: bool, threads: usize, slots: usize, cancel: &AtomicBool, started: &dyn Fn(&std::process::Child)) -> Result<Server, String> {
    let port = TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map(|a| a.port()).map_err(|e| format!("no free port for the translation program ({e})"))?;
    let mut args: Vec<String> = vec![
        "-m".into(), addons.file(AddonId::Translate, "model.gguf").to_string_lossy().into(),
        "-c".into(), (1024 * slots).to_string(), "-np".into(), slots.to_string(), "-t".into(), threads.to_string(),
        "--host".into(), "127.0.0.1".into(), "--port".into(), port.to_string(), "--no-webui".into(), "--offline".into(),
    ];
    if gpu {
        args.extend(["-ngl".into(), "99".into()]);
    } else {
        args.extend(["-ngl".into(), "0".into(), "-dev".into(), "none".into()]);
    }
    let exe = addons.file(AddonId::Translate, "llama-server.exe");
    let mut cmd = proc::command(&exe, &args, !gpu);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("the translation program didn't start ({e})"))?;
    proc::keep_with_us(&child);
    started(&child);
    let said = Arc::new(Mutex::new(Vec::<String>::new()));
    for stream in [child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>), child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>)].into_iter().flatten() {
        let said = said.clone();
        std::thread::spawn(move || {
            for line in BufReader::new(stream).lines() {
                let Ok(l) = line else { break };
                let mut s = said.lock().unwrap();
                s.push(l);
                if s.len() > 40 {
                    s.remove(0);
                }
            }
        });
    }
    let server = Server { child, port, slots, said };
    let clock = Instant::now();
    let mut server = server;
    while clock.elapsed() < Duration::from_secs(120) {
        if cancel.load(Ordering::Relaxed) {
            return Err(crate::CANCELLED.into());
        }
        if let Ok(Some(_)) = server.child.try_wait() {
            break;
        }
        if let Ok((200, _)) = http(port, "GET", "/health", None, Duration::from_secs(1)) {
            return Ok(server);
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    let last = {
        let s = server.said.lock().unwrap();
        s.iter().rev().find(|l| l.contains("error") || l.contains("failed")).or(s.last()).cloned().unwrap_or_default()
    };
    Err(format!("the translation program didn't start{}", if last.is_empty() { String::new() } else { format!(" ({})", last.trim()) }))
}

/// A plain HTTP/1.1 request to the local server: (status, body).
fn http(port: u16, method: &str, path: &str, body: Option<&str>, timeout: Duration) -> Result<(u16, String), String> {
    let mut s = TcpStream::connect_timeout(&([127, 0, 0, 1], port).into(), timeout.min(Duration::from_secs(5))).map_err(|e| e.to_string())?;
    s.set_read_timeout(Some(timeout)).ok();
    s.set_write_timeout(Some(timeout)).ok();
    let body = body.unwrap_or("");
    let req = format!("{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
    s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut r = BufReader::new(s);
    let mut status_line = String::new();
    r.read_line(&mut status_line).map_err(|e| e.to_string())?;
    let status: u16 = status_line.split_whitespace().nth(1).and_then(|v| v.parse().ok()).ok_or("no answer")?;
    let mut length: Option<usize> = None;
    let mut chunked = false;
    loop {
        let mut h = String::new();
        if r.read_line(&mut h).map_err(|e| e.to_string())? == 0 {
            break;
        }
        let h = h.trim_end();
        if h.is_empty() {
            break;
        }
        let low = h.to_ascii_lowercase();
        if let Some(v) = low.strip_prefix("content-length:") {
            length = v.trim().parse().ok();
        }
        if low.starts_with("transfer-encoding:") && low.contains("chunked") {
            chunked = true;
        }
    }
    let mut out = Vec::new();
    if chunked {
        loop {
            let mut size = String::new();
            r.read_line(&mut size).map_err(|e| e.to_string())?;
            let n = usize::from_str_radix(size.trim().split(';').next().unwrap_or("0"), 16).unwrap_or(0);
            if n == 0 {
                break;
            }
            let mut chunk = vec![0u8; n + 2];
            r.read_exact(&mut chunk).map_err(|e| e.to_string())?;
            out.extend_from_slice(&chunk[..n]);
        }
    } else if let Some(n) = length {
        out.resize(n, 0);
        r.read_exact(&mut out).map_err(|e| e.to_string())?;
    } else {
        r.read_to_end(&mut out).map_err(|e| e.to_string())?;
    }
    Ok((status, String::from_utf8_lossy(&out).into_owned()))
}

fn json_str(s: &str) -> String {
    let mut o = String::with_capacity(s.len() + 2);
    o.push('"');
    for c in s.chars() {
        match c {
            '"' => o.push_str("\\\""),
            '\\' => o.push_str("\\\\"),
            '\n' => o.push_str("\\n"),
            '\r' => o.push_str("\\r"),
            '\t' => o.push_str("\\t"),
            c if (c as u32) < 0x20 => o.push_str(&format!("\\u{:04x}", c as u32)),
            c => o.push(c),
        }
    }
    o.push('"');
    o
}

/// choices[0].message.content of an OpenAI-style answer (a small JSON reader: only what's needed).
fn content_of(answer: &str) -> Option<String> {
    let at = answer.find("\"choices\"")?;
    let rest = &answer[at..];
    let m = rest.find("\"message\"")?;
    let rest = &rest[m..];
    let c = rest.find("\"content\"")?;
    let rest = rest[c + 9..].trim_start().strip_prefix(':')?.trim_start();
    if rest.starts_with("null") {
        return Some(String::new());
    }
    let mut chars = rest.strip_prefix('"')?.chars();
    let mut out = String::new();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => return Some(out),
            '\\' => match chars.next()? {
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'b' => out.push('\u{8}'),
                'f' => out.push('\u{c}'),
                'u' => {
                    let hex: String = chars.by_ref().take(4).collect();
                    let mut v = u32::from_str_radix(&hex, 16).ok()?;
                    if (0xD800..0xDC00).contains(&v) {
                        // a surrogate pair
                        let rest: String = chars.by_ref().take(6).collect();
                        if let Some(lo) = rest.strip_prefix("\\u").and_then(|h| u32::from_str_radix(h, 16).ok()) {
                            v = 0x10000 + ((v - 0xD800) << 10) + (lo - 0xDC00);
                        }
                    }
                    out.push(char::from_u32(v).unwrap_or('\u{fffd}'));
                }
                o => out.push(o),
            },
            c => out.push(c),
        }
    }
    None
}

/// One text into `language` (its English name).
fn ask(port: u16, text: &str, language: &str) -> Result<String, String> {
    let prompt = format!("Translate the following text into {language}. Note that you should only output the translated result without any additional explanation:\n\n{text}");
    let body = format!(
        "{{\"messages\":[{{\"role\":\"user\",\"content\":{}}}],\"temperature\":0,\"top_k\":1,\"max_tokens\":300,\"repeat_penalty\":1.05,\"cache_prompt\":true}}",
        json_str(&prompt)
    );
    let (status, answer) = http(port, "POST", "/v1/chat/completions", Some(&body), Duration::from_secs(120))?;
    if status != 200 {
        return Err(format!("the translation program answered {status}"));
    }
    let en = content_of(&answer).ok_or("the translation program's answer couldn't be read")?;
    Ok(clean(text, &en))
}

/// Only the translation: as many lines as the original, no quotes it didn't have, no runaway repeats (1.x's Clean).
pub fn clean(original: &str, en: &str) -> String {
    let mut en = en.to_string();
    while let (Some(a), Some(b)) = (en.find("<think>"), en.find("</think>")) {
        if b < a {
            break;
        }
        en.replace_range(a..b + 8, "");
    }
    let mut en = en.replace("\r\n", "\n").trim().to_string();
    let quotes_open = ['"', '“', '«', '\''];
    let quotes_close = ['"', '”', '»', '\''];
    let first = en.chars().next();
    let last = en.chars().last();
    if en.chars().count() > 1 && first.is_some_and(|c| quotes_open.contains(&c)) && last.is_some_and(|c| quotes_close.contains(&c)) && !original.trim().starts_with(quotes_open) {
        let inner: Vec<char> = en.chars().collect();
        en = inner[1..inner.len() - 1].iter().collect::<String>().trim().to_string();
    }
    if !original.contains('\n') {
        // (1.x: newlines and the spaces around them become one space)
        en = en.split('\n').map(|l| l.trim()).filter(|l| !l.is_empty()).collect::<Vec<_>>().join(" ");
    }
    let limit = 3 * original.chars().count() + 40;
    if en.chars().count() > limit {
        en = en.chars().take(limit).collect::<String>().trim_end().to_string() + "...";
    }
    en
}

/// The translator kept running for one line at a time (2.0's word card, 1.34's LineTranslator): any of the three
/// languages. Dropping it ends it.
pub struct LineServer(Mutex<Server>, u16);

impl LineServer {
    /// `started` gets the program as soon as it runs, before the model has loaded (so it can be ended meanwhile).
    pub fn start(addons: &Addons, gpu: bool, started: &dyn Fn(&std::process::Child)) -> Result<LineServer, String> {
        let s = start(addons, gpu, proc::threads(), 1, &AtomicBool::new(false), started)?;
        let port = s.port;
        Ok(LineServer(Mutex::new(s), port))
    }
    pub fn alive(&self) -> bool {
        self.0.lock().is_ok_and(|mut s| matches!(s.child.try_wait(), Ok(None)))
    }
    /// `language` = "English", "Dutch", "Russian".
    pub fn ask(&self, text: &str, language: &str) -> Result<String, String> {
        ask(self.1, text, language)
    }
}

/// What a run used and did.
#[derive(Clone, Debug, Default)]
pub struct Ran {
    /// "graphics card" / "processor" (the last one used).
    pub on: String,
    pub done: usize,
}

/// Translates `texts[i]` for every i in `order`; `done(i, english)` as soon as each is ready (from worker threads,
/// one at a time). Cancel stops within a moment; what was done stays done.
pub fn run(addons: &Addons, texts: &[String], order: &[usize], device: Device, cancel: &AtomicBool, done: &(dyn Fn(usize, String) + Sync), progress: &(dyn Fn(usize) + Sync)) -> Result<Ran, String> {
    let left = Mutex::new(order.iter().copied().collect::<std::collections::VecDeque<usize>>());
    let mut gpu = match device {
        Device::Gpu => true,
        Device::Cpu => false,
        Device::Auto => crate::addons::gpu().level >= 2,
    };
    let finished = AtomicUsize::new(0);
    let threads = proc::threads();
    let mut ran = Ran::default();
    let mut attempts = 0;
    while attempts < 2 && !left.lock().unwrap().is_empty() {
        attempts += 1;
        if cancel.load(Ordering::Relaxed) {
            return Err(crate::CANCELLED.into());
        }
        let server = match start(addons, gpu, threads, if gpu { 8 } else { 4 }, cancel, &|_| {}) {
            Ok(s) => s,
            Err(e) if e == crate::CANCELLED => return Err(e),
            Err(e) => {
                if !gpu {
                    return Err(e);
                }
                gpu = false; // no luck on the graphics card: the processor
                attempts -= 1;
                continue;
            }
        };
        ran.on = if gpu { "graphics card" } else { "processor" }.into();
        let failed: Mutex<Option<String>> = Mutex::new(None);
        let (port, slots) = (server.port, server.slots);
        let process = {
            use std::os::windows::io::AsRawHandle;
            server.child.as_raw_handle() as usize
        };
        let workers_done = AtomicUsize::new(0);
        std::thread::scope(|sc| {
            // Cancel ends the server at once: the lines being worked on fail at once instead of finishing
            // (a processor line takes about a second).
            sc.spawn(|| {
                while workers_done.load(Ordering::Relaxed) < slots {
                    if cancel.load(Ordering::Relaxed) {
                        unsafe {
                            let _ = windows::Win32::System::Threading::TerminateProcess(windows::Win32::Foundation::HANDLE(process as *mut _), 1);
                        }
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(15));
                }
            });
            for _ in 0..slots {
                sc.spawn(|| {
                    let _count = Counted(&workers_done);
                    while !cancel.load(Ordering::Relaxed) && failed.lock().unwrap().is_none() {
                        let Some(i) = left.lock().unwrap().pop_front() else { return };
                        let t = &texts[i];
                        let r = if t.trim().is_empty() { Ok(String::new()) } else { ask(port, t, "English") };
                        match r {
                            Ok(en) => {
                                done(i, en);
                                progress(finished.fetch_add(1, Ordering::Relaxed) + 1);
                            }
                            Err(e) => {
                                left.lock().unwrap().push_front(i);
                                if !cancel.load(Ordering::Relaxed) {
                                    *failed.lock().unwrap() = Some(e);
                                }
                            }
                        }
                    }
                });
            }
        });
        drop(server);
        if cancel.load(Ordering::Relaxed) {
            return Err(crate::CANCELLED.into());
        }
        let f = failed.into_inner().unwrap();
        match f {
            None => {
                ran.done = finished.load(Ordering::Relaxed);
                return Ok(ran);
            }
            Some(e) if !gpu => return Err(format!("the translation stopped ({e})")),
            Some(_) => gpu = false, // the card gave up halfway: the processor does the rest
        }
    }
    ran.done = finished.load(Ordering::Relaxed);
    Ok(ran)
}

/// Counts a worker as done when it ends, however it ends.
struct Counted<'a>(&'a AtomicUsize);
impl Drop for Counted<'_> {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::Relaxed);
    }
}

/// For the error report / tests: is the add-on's program there.
pub fn ready(addons: &Addons) -> bool {
    addons.installed(AddonId::Translate)
}

#[cfg(test)]
mod tests {
    #[test]
    fn content() {
        let a = r#"{"choices":[{"finish_reason":"stop","index":0,"message":{"role":"assistant","content":"Hello \"you\"\nthere é"}}]}"#;
        assert_eq!(super::content_of(a).unwrap(), "Hello \"you\"\nthere é");
        assert_eq!(super::clean("Привет", "\"Hello\""), "Hello");
    }
}
