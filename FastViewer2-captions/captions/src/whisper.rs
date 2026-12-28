// Whisper (whisper.cpp's whisper-cli.exe from 1.x's add-on folder) and the language check, as 1.x runs them
// (Captions.cs Transcribe, Parakeet.cs DetectLanguage): "-ml 84 -sow -np -sns -mc 0", half the logical processors,
// below-normal priority, lines "[from --> to] text" read as they are printed and filtered as they come.
// New: whisper-cli's own progress ("-pp") moves the progress line instead of a guess between half minutes.
use crate::addons::{AddonId, Addons};
use crate::proc::{self, Ran};
use crate::subs::Cue;
use crate::tidy;
use regex::Regex;
use std::path::Path;
use std::sync::LazyLock;
use std::sync::atomic::AtomicBool;

static LINE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^\[(\d+):(\d+):(\d+)[.,](\d+)\s*-->\s*(\d+):(\d+):(\d+)[.,](\d+)\]\s*(.*)$").unwrap());
static PROGRESS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"progress\s*=\s*(\d+)%").unwrap());
static LANG: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"auto-detected language: (\w+) \(p = ([\d.]+)\)").unwrap());

fn at(c: &regex::Captures, g: usize) -> f64 {
    let n = |i: usize| c[i].parse::<f64>().unwrap_or(0.0);
    let ms: String = format!("{:0<3}", &c[g + 3]).chars().take(3).collect();
    n(g) * 3600.0 + n(g + 1) * 60.0 + n(g + 2) + ms.parse::<f64>().unwrap_or(0.0) / 1000.0
}

/// One "[from --> to] text" line of whisper-cli or the Parakeet child.
pub fn parse_line(text: &str) -> Option<Cue> {
    let m = LINE.captures(text.trim())?;
    Some(Cue { from: at(&m, 1), to: at(&m, 5), text: m[9].trim().to_string(), ..Default::default() })
}

/// What a transcription run gives: the raw lines (filtered as 1.x does while writing, NOT tidied) and what it said.
pub struct Raw {
    pub cues: Vec<Cue>,
    pub said: Vec<String>,
}

/// Reads a running transcriber's output: lines become cues (filtered), progress moves, each kept line goes to
/// `on_line` as 1.x shows it while writing. Shared by Whisper and Parakeet. Both write in steps (Whisper half a
/// minute, Parakeet a piece of ~20 s): between steps the progress moves on at the speed measured so far (1.x's
/// way), so the line never sits still.
pub struct Reader<'a> {
    pub seconds: f64,
    pub cues: Vec<Cue>,
    pub said: Vec<String>,
    pub real: f64,
    pub on_line: &'a mut dyn FnMut(&Cue),
    pub on_progress: &'a mut dyn FnMut(f64),
    /// Seconds of sound written per step.
    pub step: f64,
    started: std::time::Instant,
    since_real: std::time::Instant,
    /// Seconds of sound per second of work (a first guess until measured).
    speed: f64,
    shown: f64,
}

impl<'a> Reader<'a> {
    pub fn new(seconds: f64, step: f64, speed: f64, on_line: &'a mut dyn FnMut(&Cue), on_progress: &'a mut dyn FnMut(f64)) -> Reader<'a> {
        let now = std::time::Instant::now();
        Reader { seconds, cues: Vec::new(), said: Vec::new(), real: 0.0, on_line, on_progress, step, started: now, since_real: now, speed, shown: 0.0 }
    }

    fn real_now(&mut self, p: f64) {
        if p <= self.real {
            return;
        }
        self.real = p.min(1.0);
        let t = self.started.elapsed().as_secs_f64();
        if t > 1.0 && self.seconds > 0.0 {
            self.speed = (self.real * self.seconds / t).max(0.2);
        }
        self.since_real = std::time::Instant::now();
        self.show(self.real.min(0.999));
    }

    fn show(&mut self, p: f64) {
        if p > self.shown {
            self.shown = p;
            (self.on_progress)(p);
        }
    }

    /// About 4 times a second while the helper works.
    pub fn idle(&mut self) {
        if self.seconds <= 0.0 {
            return;
        }
        // (4d) straight with the time this step should take at the speed measured (or learned before), not a curve
        // that slows from the start: the line moves evenly with the work
        let part = (1.0 - self.real).min(self.step / self.seconds);
        let k = crate::pace::eased(self.since_real.elapsed().as_secs_f64(), self.step.min(self.seconds) / self.speed.max(0.05));
        self.show((self.real + part * k).min(0.99));
    }

    pub fn text(&mut self, text: &str) {
        let t = text.trim();
        if let Some(mut c) = parse_line(t) {
            if self.seconds > 0.0 {
                self.real_now((c.to / self.seconds).min(1.0));
                // (new in 2.0) nothing is said after the sound ends: Whisper's last half-minute window runs past the
                // end and it fills that with made-up lines ("We'll see you next time" on a 30 s clip at 30-60 s)
                if c.from >= self.seconds - 0.05 {
                    return;
                }
                c.to = c.to.min(self.seconds);
            }
            if tidy::accept(&self.cues, &c) {
                (self.on_line)(&tidy::live(&c));
                self.cues.push(c);
            }
            return;
        }
        if let Some(m) = PROGRESS.captures(t) {
            // whisper-cli's own progress (of the whole file)
            self.real_now(m[1].parse::<f64>().unwrap_or(0.0) / 100.0);
            return;
        }
        if let Some(p) = t.strip_prefix("P ").and_then(|v| v.trim().parse::<f64>().ok()) {
            // the Parakeet child's progress
            self.real_now(p);
            return;
        }
        if self.said.len() < 400 {
            self.said.push(t.to_string());
        }
    }
}

/// The reason in plain words when a helper ended with `code`.
pub fn failure(code: i32, said: &[String], what: &str) -> String {
    if let Some(r) = proc::exit_reason(code) {
        return r.to_string();
    }
    if let Some(e) = said.iter().rev().find_map(|l| l.strip_prefix("E ")) {
        return e.to_string();
    }
    match said.iter().rev().find(|l| l.contains("error") || l.contains("failed")) {
        Some(l) => format!("{what} stopped ({})", l.trim()),
        None => format!("{what} stopped with error {code}"),
    }
}

/// Whisper on a 16 kHz mono .wav. `language` "auto" or a code.
#[allow(clippy::too_many_arguments)]
pub fn transcribe(addons: &Addons, wav: &Path, seconds: f64, language: &str, threads: usize, cancel: &AtomicBool, on_line: &mut dyn FnMut(&Cue), on_progress: &mut dyn FnMut(f64), extra: &[&str], speed: f64) -> Result<Raw, String> {
    let exe = addons.file(AddonId::Whisper, "whisper-cli.exe");
    let model = addons.whisper_model();
    let wav = &std::path::absolute(wav).unwrap_or(wav.to_path_buf()); // (it runs in its own folder)
    let mut args: Vec<String> = vec!["-m".into(), model.to_string_lossy().into(), "-f".into(), wav.to_string_lossy().into(), "-l".into(), language.into(), "-t".into(), threads.to_string()];
    for a in ["-ml", "84", "-sow", "-np", "-sns", "-mc", "0", "-pp"] {
        args.push(a.into());
    }
    args.extend(extra.iter().map(|s| s.to_string()));
    let r = std::cell::RefCell::new(Reader::new(seconds, 30.0, speed, on_line, on_progress));
    let ran = proc::run(&exe, &args, true, cancel, &mut |t| r.borrow_mut().text(t), &mut || r.borrow_mut().idle())?;
    let r = r.into_inner();
    match ran {
        Ran::Cancelled => Err(crate::CANCELLED.into()),
        Ran::Exit(0) => Ok(Raw { cues: r.cues, said: r.said }),
        Ran::Exit(code) => Err(failure(code, &r.said, "Whisper")),
    }
}

/// The language spoken: six 5-second bits from across the sound (15%...90%; under a minute: its first 30 s) put
/// together into one 30-second sample, named by Whisper's SMALL model in about 3 s. None when unsure (p < 0.3).
/// (1.x's DetectLanguage. whisper-cli's own -dl always listens to the first 30 s: a film's opening said "en".)
pub fn detect_language(addons: &Addons, samples: &[i16], temp: &Path, threads: usize, cancel: &AtomicBool, on_idle: &mut dyn FnMut()) -> Result<Option<(String, f64)>, String> {
    let rate = crate::speech::RATE as usize;
    let mut piece: Vec<i16> = Vec::new();
    if samples.len() < 60 * rate {
        piece.extend_from_slice(&samples[..samples.len().min(30 * rate)]);
    } else {
        for at in [0.15, 0.3, 0.45, 0.6, 0.75, 0.9] {
            let from = (samples.len() as f64 * at) as usize;
            piece.extend_from_slice(&samples[from..(from + 5 * rate).min(samples.len())]);
        }
    }
    let wav = std::path::absolute(temp.join("lang.wav")).unwrap_or(temp.join("lang.wav"));
    crate::speech::write_wav(&wav, &piece)?;
    let exe = addons.file(AddonId::Whisper, "whisper-cli.exe");
    let model = addons.file(AddonId::Whisper, "model.bin");
    let args: Vec<String> = vec!["-m".into(), model.to_string_lossy().into(), "-f".into(), wav.to_string_lossy().into(), "-l".into(), "auto".into(), "-dl".into(), "-t".into(), threads.to_string()];
    let mut found: Option<(String, f64)> = None;
    let ran = proc::run(&exe, &args, true, cancel, &mut |t| {
        if let Some(m) = LANG.captures(t) {
            found = Some((m[1].to_string(), m[2].parse().unwrap_or(0.0)));
        }
    }, on_idle);
    let _ = std::fs::remove_file(&wav);
    match ran? {
        Ran::Cancelled => Err(crate::CANCELLED.into()),
        Ran::Exit(_) => Ok(found.filter(|f| f.1 >= 0.3)),
    }
}

/// Languages offered in Settings ("Language spoken in your videos"): 1.x's list.
pub const LANGUAGE_NAMES: [&str; 16] = ["Detect automatically", "English", "Dutch", "German", "Russian", "Slovak", "Chinese", "French", "Spanish", "Polish", "Ukrainian", "Italian", "Portuguese", "Turkish", "Japanese", "Korean"];
pub const LANGUAGE_CODES: [&str; 16] = ["auto", "en", "nl", "de", "ru", "sk", "zh", "fr", "es", "pl", "uk", "it", "pt", "tr", "ja", "ko"];
