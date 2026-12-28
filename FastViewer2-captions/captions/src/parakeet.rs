// Parakeet (NVIDIA Parakeet TDT 0.6B v3, run by transcribe.cpp's transcribe.dll from 1.x's add-on folder), as 1.x's
// Parakeet.cs: a hidden second process (here the app's own exe with CHILD_ARG) loads the dll, cuts the sound into
// ~20 s pieces at the quietest half second (sound up to 5 minutes in one go: songs, clips), asks for word times and
// prints "[from --> to]  text" lines the way whisper-cli does (pause > 0.8 s, 84 characters, a sentence end after
// 20), "E <reason>" when it can't. New: "P <fraction>" after every piece, so the progress line is real.
// A crash in the dll ends only the child.
use crate::addons::{AddonId, Addons};
use crate::proc::{self, Ran};
use crate::subs::Cue;
use crate::whisper::{Raw, Reader};
use std::io::Write;
use std::path::Path;
use std::sync::atomic::AtomicBool;

/// The argument that makes the app's exe the Parakeet child: `<exe> --fvcaptions-parakeet <wav> <add-on folder> <threads>`.
pub const CHILD_ARG: &str = "--fvcaptions-parakeet";

/// The languages it was made for (the model card).
pub const LANGUAGES: [&str; 25] = ["bg", "hr", "cs", "da", "nl", "en", "et", "fi", "fr", "de", "el", "hu", "it", "lv", "lt", "mt", "pl", "pt", "ro", "ru", "sk", "sl", "es", "sv", "uk"];

pub fn knows(language: &str) -> bool {
    LANGUAGES.contains(&language)
}

/// Runs the child on a 16 kHz mono .wav.
#[allow(clippy::too_many_arguments)]
pub fn transcribe(helper: &Path, addons: &Addons, wav: &Path, seconds: f64, threads: usize, cancel: &AtomicBool, on_line: &mut dyn FnMut(&Cue), on_progress: &mut dyn FnMut(f64), speed: f64) -> Result<Raw, String> {
    let wav = std::path::absolute(wav).unwrap_or(wav.to_path_buf()); // (the child runs in the helper's folder)
    let args = vec![CHILD_ARG.to_string(), wav.to_string_lossy().into(), addons.dir(AddonId::Parakeet).to_string_lossy().into(), threads.to_string()];
    let r = std::cell::RefCell::new(Reader::new(seconds, if seconds <= 300.0 { seconds.max(1.0) } else { 20.0 }, speed, on_line, on_progress));
    let ran = proc::run(helper, &args, true, cancel, &mut |t| r.borrow_mut().text(t), &mut || r.borrow_mut().idle())?;
    let r = r.into_inner();
    match ran {
        Ran::Cancelled => Err(crate::CANCELLED.into()),
        Ran::Exit(0) => Ok(Raw { cues: r.cues, said: r.said }),
        Ran::Exit(code) => Err(crate::whisper::failure(code, &r.said, "Parakeet")),
    }
}

// ---------------------------------------------------------------- the child

type FnInit = unsafe extern "C" fn(*mut u8);
type FnInitBackends = unsafe extern "C" fn(*const u8) -> i32;
type FnOpen = unsafe extern "C" fn(*const u8, *mut u8, *mut u8, *mut *mut u8) -> i32;
type FnClose = unsafe extern "C" fn(*mut u8);
type FnRun = unsafe extern "C" fn(*mut u8, *const f32, i32, *mut u8) -> i32;
type FnNWords = unsafe extern "C" fn(*mut u8) -> i32;
type FnGetWord = unsafe extern "C" fn(*mut u8, i32, *mut u8) -> i32;
type FnStatus = unsafe extern "C" fn(i32) -> *const u8;

struct Dll {
    init_backends: FnInitBackends,
    load_init: FnInit,
    session_init: FnInit,
    run_init: FnInit,
    open: FnOpen,
    close: FnClose,
    run: FnRun,
    n_words: FnNWords,
    word_init: FnInit,
    get_word: FnGetWord,
    status: FnStatus,
}

fn load_dll(dir: &Path) -> Result<Dll, String> {
    use windows::Win32::System::LibraryLoader::*;
    use windows::core::*;
    unsafe {
        let _ = SetDllDirectoryW(&HSTRING::from(dir.as_os_str()));
        let h = LoadLibraryW(&HSTRING::from(dir.join("transcribe.dll").as_os_str())).map_err(|_| "its program files couldn't be loaded".to_string())?;
        macro_rules! f {
            ($name:literal) => {{
                let p = GetProcAddress(h, PCSTR(concat!($name, "\0").as_ptr())).ok_or_else(|| "its program files couldn't be loaded".to_string())?;
                std::mem::transmute(p)
            }};
        }
        Ok(Dll {
            init_backends: f!("transcribe_init_backends"),
            load_init: f!("transcribe_model_load_params_init"),
            session_init: f!("transcribe_session_params_init"),
            run_init: f!("transcribe_run_params_init"),
            open: f!("transcribe_open"),
            close: f!("transcribe_close"),
            run: f!("transcribe_run"),
            n_words: f!("transcribe_n_words"),
            word_init: f!("transcribe_word_init"),
            get_word: f!("transcribe_get_word"),
            status: f!("transcribe_status_string"),
        })
    }
}

/// A zeroed buffer filled by its own _init (which writes its size and the defaults); 8-aligned.
fn params(size: usize, init: FnInit) -> Vec<u64> {
    let mut v = vec![0u64; size / 8];
    unsafe { init(v.as_mut_ptr() as *mut u8) };
    v
}

fn put_i32(v: &mut [u64], offset: usize, value: i32) {
    let b = v.as_mut_ptr() as *mut u8;
    unsafe { (b.add(offset) as *mut i32).write_unaligned(value) };
}

unsafe fn cstr(p: *const u8) -> String {
    if p.is_null() {
        return String::new();
    }
    let mut n = 0;
    while unsafe { *p.add(n) } != 0 {
        n += 1;
    }
    String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(p, n) }).into_owned()
}

/// The child's main: call it first thing in the exe when `args[1] == CHILD_ARG` and exit with what it returns.
/// `args` = the whole command line (args[0] the exe).
pub fn child_main(args: &[String]) -> i32 {
    let out = std::io::stdout();
    let mut out = out.lock();
    match child(args, &mut out) {
        Ok(()) => 0,
        Err(e) => {
            let _ = writeln!(out, "E {}", e.replace(['\r', '\n'], " "));
            let _ = out.flush();
            1
        }
    }
}

fn child(args: &[String], out: &mut dyn Write) -> Result<(), String> {
    if args.len() < 5 {
        return Err("wrong arguments".into());
    }
    let wav = Path::new(&args[2]);
    let dir = Path::new(&args[3]);
    let threads: i32 = args[4].parse().unwrap_or(4);
    // (tests) a 5th argument: the longest sound written in one go, seconds (default 300, 1.x's)
    let one_go: usize = args.get(5).and_then(|v| v.parse().ok()).unwrap_or(300);
    let dll = load_dll(dir)?;
    let check = |status: i32, what: &str| -> Result<(), String> {
        if status == 0 {
            return Ok(());
        }
        let text = unsafe { cstr((dll.status)(status)) };
        Err(format!("{what} failed: {}", if text.is_empty() { format!("error {status}") } else { text }))
    };
    let z = |s: &str| {
        let mut b = s.as_bytes().to_vec();
        b.push(0);
        b
    };
    unsafe {
        check((dll.init_backends)(z(&dir.to_string_lossy()).as_ptr()), "starting")?;
        let mut load = params(64, dll.load_init);
        let mut sess = params(64, dll.session_init);
        put_i32(&mut load, 8, 1); // backend: the processor (TRANSCRIBE_BACKEND_CPU)
        put_i32(&mut sess, 8, threads);
        let mut session: *mut u8 = std::ptr::null_mut();
        check((dll.open)(z(&dir.join("model.gguf").to_string_lossy()).as_ptr(), load.as_mut_ptr() as *mut u8, sess.as_mut_ptr() as *mut u8, &mut session), "loading the model")?;
        let (pcm, _) = crate::speech::read_wav(wav)?;
        let cuts = cuts_with(&pcm, one_go);
        // (tests) FVCAPTIONS_WORDS=<file>: every word's raw times go there too ("piece start \t from \t to \t word"),
        // so how lines are cut can be tried again without writing the sound again (fvcap relines)
        let mut dump = std::env::var_os("FVCAPTIONS_WORDS").and_then(|p| std::fs::File::create(p).ok()).map(std::io::BufWriter::new);
        let mut word = [0u64; 16];
        for k in 0..cuts.len() - 1 {
            let (from, n) = (cuts[k], cuts[k + 1] - cuts[k]);
            let piece: Vec<f32> = pcm[from..from + n].iter().map(|&s| s as f32 / 32768.0).collect();
            let mut run = params(256, dll.run_init);
            put_i32(&mut run, 12, 3); // timestamps: per word
            check((dll.run)(session, piece.as_ptr(), n as i32, run.as_mut_ptr() as *mut u8), "writing")?;
            let mut words: Vec<(f64, f64, String)> = Vec::new();
            for i in 0..(dll.n_words)(session) {
                word = [0u64; 16];
                (dll.word_init)(word.as_mut_ptr() as *mut u8);
                if (dll.get_word)(session, i, word.as_mut_ptr() as *mut u8) != 0 {
                    continue;
                }
                let text = cstr(word[5] as usize as *const u8).trim().to_string();
                if !text.is_empty() {
                    words.push((word[1] as i64 as f64 / 1000.0, word[2] as i64 as f64 / 1000.0, text));
                }
            }
            if let Some(d) = dump.as_mut() {
                for w in &words {
                    let _ = writeln!(d, "{:.3}\t{:.3}\t{:.3}\t{}", from as f64 / 16000.0, w.0, w.1, w.2);
                }
                let _ = d.flush();
            }
            print_lines(out, &words, from as f64 / 16000.0);
            let _ = writeln!(out, "P {:.4}", cuts[k + 1] as f64 / pcm.len().max(1) as f64);
            let _ = out.flush();
        }
        let _ = word;
        (dll.close)(session);
    }
    Ok(())
}

fn clock(t: f64) -> String {
    let ms = (t.max(0.0) * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

/// Words into caption lines ("[from --> to]  text", whisper-cli's form) for one piece; `offset` = the piece's start.
pub fn print_lines(out: &mut dyn Write, words: &[(f64, f64, String)], offset: f64) {
    for l in cut_lines(words) {
        let _ = writeln!(out, "[{} --> {}]  {}", clock(l.0 + offset), clock(l.1 + offset), l.2);
    }
}

/// 1.x's PrintLines (Whisper's "-ml 84 -sow" rules), kept for comparison in tests.
pub fn cut_lines_1x(words: &[(f64, f64, String)]) -> Vec<(f64, f64, String)> {
    let mut lines = Vec::new();
    let mut line: Vec<&(f64, f64, String)> = Vec::new();
    let flush = |lines: &mut Vec<(f64, f64, String)>, line: &mut Vec<&(f64, f64, String)>| {
        if !line.is_empty() {
            let text: Vec<&str> = line.iter().map(|w| w.2.as_str()).collect();
            lines.push((line[0].0, line[line.len() - 1].1, text.join(" ")));
            line.clear();
        }
    };
    for w in words {
        if let Some(last) = line.last() {
            let length: usize = line.iter().map(|x| x.2.chars().count() + 1).sum::<usize>() - 1;
            let end = last.2.chars().last().unwrap_or(' ');
            if w.0 - last.1 > 0.8 || length + 1 + w.2.chars().count() > 84 || (".?!".contains(end) && length >= 20) {
                flush(&mut lines, &mut line);
            }
        }
        line.push(w);
    }
    flush(&mut lines, &mut line);
    lines
}

/// The longest a word is taken to be heard: Parakeet stretches a word's end over the silence or music after it (a
/// last word before a pause, a lone word after music), which made lines look longer than they were spoken.
fn heard_end(w: &(f64, f64, String)) -> f64 {
    w.1.min(w.0 + 0.3 + 0.08 * w.2.chars().count() as f64).max(w.0 + 0.05)
}

/// How long a line wants to be shown at least (the user's rule: ~0.7 s + characters / 17).
pub fn reading_least(text: &str) -> f64 {
    0.7 + text.chars().count() as f64 / 17.0
}

/// Words into caption lines that start at their first word's real start:
/// - a new line after a pause (0.8 s from where the last word is heard to end), at 84 characters, or after a
///   sentence end once there are 20;
/// - a line spoken longer than the tidy reading time (`subs::reading_time`) is cut at its widest pause, so tidying
///   never moves its start later (1.x's late starts: a long line kept its END and started seconds late);
/// - shown from its first word until the last is heard, or for `reading_least` when there's room before the next
///   line; never over the next line.
pub fn cut_lines(words: &[(f64, f64, String)]) -> Vec<(f64, f64, String)> {
    // 1. groups by pause, length, sentence end
    let mut groups: Vec<Vec<&(f64, f64, String)>> = Vec::new();
    let mut line: Vec<&(f64, f64, String)> = Vec::new();
    for w in words {
        if let Some(last) = line.last() {
            let length: usize = line.iter().map(|x| x.2.chars().count() + 1).sum::<usize>() - 1;
            let end = last.2.chars().last().unwrap_or(' ');
            if w.0 - heard_end(last) > 0.8 || length + 1 + w.2.chars().count() > 84 || (".?!".contains(end) && length >= 20) {
                groups.push(std::mem::take(&mut line));
            }
        }
        line.push(w);
    }
    if !line.is_empty() {
        groups.push(line);
    }
    // 2. a line spoken longer than its reading time: cut at the widest pause (a sentence end counts double)
    let text_of = |g: &[&(f64, f64, String)]| g.iter().map(|w| w.2.as_str()).collect::<Vec<_>>().join(" ");
    let mut cut: Vec<Vec<&(f64, f64, String)>> = Vec::new();
    let mut todo: Vec<Vec<&(f64, f64, String)>> = groups.into_iter().rev().collect();
    while let Some(g) = todo.pop() {
        let span = heard_end(g[g.len() - 1]) - g[0].0;
        if g.len() < 2 || span <= crate::subs::reading_time(&text_of(&g)) {
            cut.push(g);
            continue;
        }
        let mut best = 1;
        let mut wide = f64::MIN;
        for i in 1..g.len() {
            let mut gap = g[i].0 - heard_end(g[i - 1]);
            if g[i - 1].2.ends_with(['.', '?', '!', ',', ';', ':']) {
                gap += 0.3;
            }
            if gap > wide {
                wide = gap;
                best = i;
            }
        }
        let (a, b) = g.split_at(best);
        todo.push(b.to_vec());
        todo.push(a.to_vec());
    }
    // 3. times
    let mut lines: Vec<(f64, f64, String)> = Vec::with_capacity(cut.len());
    for (i, g) in cut.iter().enumerate() {
        let text = text_of(g);
        let from = g[0].0;
        let next = cut.get(i + 1).map(|n| n[0].0).unwrap_or(f64::MAX);
        let heard = heard_end(g[g.len() - 1]);
        let to = heard.max(from + reading_least(&text)).min(next).max(heard.min(next)).max(from + 0.05);
        lines.push((from, to, text));
    }
    lines
}

/// Pieces of about 20 s, each cut at the quietest half second between 15 and 25 s; up to 5 minutes in one go
/// (1.x's Cuts: 20 s pieces were best on the film, one piece best on songs).
pub fn cuts(pcm: &[i16]) -> Vec<usize> {
    cuts_with(pcm, 300)
}

/// `one_go`: sound up to this many seconds is written in one piece.
pub fn cuts_with(pcm: &[i16], one_go: usize) -> Vec<usize> {
    const FRAME: usize = 1600; // 100 ms
    let frames = pcm.len() / FRAME;
    let loud: Vec<f64> = (0..frames).map(|i| pcm[i * FRAME..(i + 1) * FRAME].iter().map(|&s| (s as f64) * (s as f64)).sum()).collect();
    let mut cuts = vec![0usize];
    let mut last = 0usize;
    while frames > one_go * 10 && frames - last > 350 {
        let (lo, hi) = (last + 150, (frames - 5).min(last + 250));
        let mut best = lo;
        let mut quiet = f64::MAX;
        for i in lo..=hi {
            let e: f64 = loud[i..i + 5].iter().sum();
            if e < quiet {
                quiet = e;
                best = i;
            }
        }
        last = best + 2;
        cuts.push(last * FRAME);
    }
    cuts.push(pcm.len());
    cuts
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::subs::reading_time;
    fn w(a: f64, b: f64, t: &str) -> (f64, f64, String) {
        (a, b, t.into())
    }

    #[test]
    fn far_first_word_split_off() {
        // the film case: a word whose end Parakeet stretched over 16 s of music, then the rest
        let words = vec![w(497.8, 513.88, "Договорились,"), w(514.1, 514.6, "трансфер"), w(514.7, 515.2, "готов.")];
        let old = cut_lines_1x(&words);
        assert_eq!(old.len(), 1); // 1.x: one line 497.8-515.2, which tidying started at ~512 s
        let l = cut_lines(&words);
        assert_eq!(l.len(), 2);
        assert_eq!(l[0].0, 497.8);
        assert_eq!(l[1].0, 514.1);
        assert!(l[0].1 <= l[1].0); // no overlap
        assert!(l[0].1 - l[0].0 >= reading_least(&l[0].2) - 1e-9); // reading time: there's room
    }

    #[test]
    fn starts_kept_by_tidy() {
        // slow speech: one group spoken over longer than its reading time is cut at its widest pause, so tidying
        // (which keeps a long line's END) never moves a start
        let words = vec![w(0.0, 0.4, "Ну"), w(0.9, 1.3, "что,"), w(1.8, 2.2, "пошли"), w(2.9, 3.3, "уже"), w(3.9, 4.4, "домой")];
        let l = cut_lines(&words);
        assert!(l.len() >= 2);
        let cues: Vec<Cue> = l.iter().map(|x| Cue { from: x.0, to: x.1, text: x.2.clone(), ..Default::default() }).collect();
        let t = crate::tidy::tidy(&cues, None);
        assert_eq!(t.len(), l.len());
        for (a, b) in t.iter().zip(&l) {
            assert_eq!(a.from, b.0, "tidy moved {:?}", b.2);
            assert!(b.1 - b.0 <= reading_time(&b.2) + 1e-9);
        }
        assert_eq!(t[0].from, 0.0);
    }

    #[test]
    fn short_lines_get_reading_time_when_there_is_room() {
        let words = vec![w(1.0, 1.3, "Да."), w(5.0, 5.4, "Нет,"), w(5.5, 5.9, "спасибо."), w(6.2, 6.5, "Иди.")];
        let l = cut_lines(&words);
        assert_eq!(l[0].0, 1.0);
        assert!((l[0].1 - (1.0 + reading_least("Да."))).abs() < 1e-9);
        for p in l.windows(2) {
            assert!(p[0].1 <= p[1].0, "overlap {:?}", p);
        }
        // (1.x cuts these words into 2 lines too: nothing here was stretched)
        assert_eq!(cut_lines_1x(&words).len(), 2);
    }
}
