// Helper programs (whisper-cli, the Parakeet child, llama-server) run out of sight: no window, below-normal priority
// when asked, and inside a job object Windows closes together with this process, so none of them can outlive
// FastViewer (1.x did that only for llama-server). Cancel ends them at once.
use std::io::Read;
use std::os::windows::process::CommandExt;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const BELOW_NORMAL_PRIORITY_CLASS: u32 = 0x0000_4000;

struct Job(windows::Win32::Foundation::HANDLE);
unsafe impl Send for Job {}
unsafe impl Sync for Job {}

fn job() -> Option<&'static Job> {
    static JOB: OnceLock<Option<Job>> = OnceLock::new();
    JOB.get_or_init(|| unsafe {
        use windows::Win32::System::JobObjects::*;
        let j = CreateJobObjectW(None, None).ok()?;
        let mut info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        SetInformationJobObject(j, JobObjectExtendedLimitInformation, &info as *const _ as *const _, std::mem::size_of_val(&info) as u32).ok()?;
        Some(Job(j))
    })
    .as_ref()
}

/// Ties a started program to this process (it ends when we end).
pub fn keep_with_us(child: &Child) {
    use std::os::windows::io::AsRawHandle;
    if let Some(j) = job() {
        unsafe {
            let _ = windows::Win32::System::JobObjects::AssignProcessToJobObject(j.0, windows::Win32::Foundation::HANDLE(child.as_raw_handle()));
        }
    }
}

pub fn command(exe: &Path, args: &[String], gentle: bool) -> Command {
    let mut c = Command::new(exe);
    c.args(args);
    if let Some(d) = exe.parent() {
        c.current_dir(d);
    }
    c.creation_flags(CREATE_NO_WINDOW | if gentle { BELOW_NORMAL_PRIORITY_CLASS } else { 0 });
    c
}

/// How a run ended.
pub enum Ran {
    Exit(i32),
    Cancelled,
}

/// Runs `exe` hidden; every piece of its output (split at line ends and carriage returns, both streams) goes to
/// `on_text` (one at a time); `on_idle` runs about 4 times a second meanwhile. Cancel ends the program at once.
pub fn run(exe: &Path, args: &[String], gentle: bool, cancel: &AtomicBool, on_text: &mut dyn FnMut(&str), on_idle: &mut dyn FnMut()) -> Result<Ran, String> {
    let mut cmd = command(exe, args, gentle);
    cmd.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = cmd.spawn().map_err(|e| format!("couldn't start {} ({e})", exe.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()))?;
    keep_with_us(&child);
    let lines: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let mut readers = Vec::new();
    for stream in [child.stdout.take().map(|s| Box::new(s) as Box<dyn Read + Send>), child.stderr.take().map(|s| Box::new(s) as Box<dyn Read + Send>)].into_iter().flatten() {
        let lines = lines.clone();
        readers.push(std::thread::spawn(move || {
            let mut stream = stream;
            let mut piece: Vec<u8> = Vec::new();
            let mut buf = [0u8; 4096];
            loop {
                let n = match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => n,
                };
                for &b in &buf[..n] {
                    if b == b'\r' || b == b'\n' {
                        if !piece.is_empty() {
                            lines.lock().unwrap().push(String::from_utf8_lossy(&piece).into_owned());
                            piece.clear();
                        }
                    } else {
                        piece.push(b);
                    }
                }
            }
            if !piece.is_empty() {
                lines.lock().unwrap().push(String::from_utf8_lossy(&piece).into_owned());
            }
        }));
    }
    let mut last_idle = Instant::now();
    let drain = |on_text: &mut dyn FnMut(&str)| {
        let got: Vec<String> = std::mem::take(&mut *lines.lock().unwrap());
        for l in got {
            on_text(&l);
        }
    };
    loop {
        drain(on_text);
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            for r in readers {
                let _ = r.join();
            }
            return Ok(Ran::Cancelled);
        }
        match child.try_wait() {
            Ok(Some(status)) => {
                for r in readers {
                    let _ = r.join();
                }
                drain(on_text);
                return Ok(Ran::Exit(status.code().unwrap_or(-1)));
            }
            Ok(None) => {}
            Err(e) => return Err(format!("lost track of the helper program ({e})")),
        }
        if last_idle.elapsed() >= Duration::from_millis(250) {
            on_idle();
            last_idle = Instant::now();
        }
        std::thread::sleep(Duration::from_millis(30));
    }
}

/// The plain reason for a helper's exit code (1.x's wording), or None for an ordinary failure.
pub fn exit_reason(code: i32) -> Option<&'static str> {
    match code as u32 {
        0xC000_0135 => Some("a part of Windows it needs is missing (install \"Microsoft Visual C++ Redistributable\" x64)"),
        0xC000_001D => Some("this PC's processor is too old for it"),
        0xC000_0005 => Some("it crashed"),
        0xC000_0017 | 0xC000_012D => Some("there isn't enough memory free for it"),
        _ => None,
    }
}

/// Half the logical processors, 1 to 8 (1.x: the cores themselves; the rest stays for the video and you).
pub fn threads() -> usize {
    (std::thread::available_parallelism().map(|n| n.get()).unwrap_or(2) / 2).clamp(1, 8)
}
