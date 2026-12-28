// Subtitle files: SubRip (.srt) and WebVTT (.vtt), read the way 1.x's Subtitles.cs reads them, plus what 1.x
// threw away: italic / bold / underline / colour runs (<i>, <b>, <u>, <font color>, VTT <c.yellow>, {\i1}) and the
// "show at the top" hint ({\an8}, VTT "line:0"). Broken files never fail: a block that can't be read is skipped,
// a cue whose end is before its start gets its reading time, numbers and VTT ids are never taken for text.
use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

/// One line of subtitles (it may hold several text lines, joined with '\n').
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Cue {
    /// Seconds on the video's own clock (the player's time).
    pub from: f64,
    pub to: f64,
    /// Plain text, tags taken out, entities decoded; text lines joined with '\n'.
    pub text: String,
    /// Its English translation (same timing), when there is one.
    pub en: Option<String>,
    /// Styling runs in `text`, counted in UTF-16 code units (what DirectWrite's DWRITE_TEXT_RANGE wants).
    pub styles: Vec<Style>,
    /// The file asked for this line at the top of the picture ({\an7}..{\an9}, VTT "line:0".."line:49%").
    pub top: bool,
}

/// A run of styled text: `start` and `len` in UTF-16 code units of `Cue::text`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Style {
    pub start: u32,
    pub len: u32,
    pub italic: bool,
    pub bold: bool,
    pub underline: bool,
    /// 0xRRGGBB
    pub color: Option<u32>,
}

/// What reading a file found, for the error report and the tests.
#[derive(Clone, Debug, Default)]
pub struct Loaded {
    pub cues: Vec<Cue>,
    /// "utf-8", "utf-8 (mark)", "utf-16le", "utf-16be", "windows-1251", ...
    pub encoding: String,
    /// Blocks skipped or repaired (a plain sentence each, at most 20).
    pub notes: Vec<String>,
}

/// Biggest file taken for subtitles (1.x: 20 MB).
pub const MAX_BYTES: u64 = 20 * 1024 * 1024;

static TIMES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:(\d+):)?(\d{1,2}):(\d{1,2})(?:[.,:](\d+))?\s*-+>\s*(?:(\d+):)?(\d{1,2}):(\d{1,2})(?:[.,:](\d+))?(.*)$").unwrap()
});
static AN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{\\an?(\d+)\}").unwrap());

/// How long a line may stay up when its own end can't be used: 1.5 s plus 60 ms a character, at most 7 s.
pub fn reading_time(text: &str) -> f64 {
    (1.5 + 0.06 * text.chars().count() as f64).min(7.0)
}

fn secs(c: &regex::Captures, g: usize) -> f64 {
    let n = |i: usize| c.get(i).map(|m| m.as_str().parse::<f64>().unwrap_or(0.0)).unwrap_or(0.0);
    let ms = c.get(g + 3).map(|m| {
        let d: String = m.as_str().chars().take(3).collect();
        format!("{:0<3}", d).parse::<f64>().unwrap_or(0.0)
    }).unwrap_or(0.0);
    n(g) * 3600.0 + n(g + 1) * 60.0 + n(g + 2) + ms / 1000.0
}

/// Parses the text of an .srt or .vtt file.
pub fn parse(text: &str) -> Vec<Cue> {
    parse_noted(text, &mut Vec::new())
}

fn parse_noted(text: &str, notes: &mut Vec<String>) -> Vec<Cue> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text).replace("\r\n", "\n").replace('\r', "\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let mut cues: Vec<(Cue, Vec<String>)> = Vec::new();
    let mut open: Option<usize> = None;
    let mut broken_ends = 0;
    for (i, raw) in lines.iter().enumerate() {
        let line = raw.trim();
        if let Some(c) = TIMES.captures(line) {
            let from = secs(&c, 1);
            let to = secs(&c, 5);
            let settings = c.get(9).map(|m| m.as_str()).unwrap_or("");
            let top = vtt_top(settings);
            let mut cue = Cue { from, to, top, ..Default::default() };
            if !(to > from) {
                cue.to = f64::NAN; // repaired below, once its text is known
                broken_ends += 1;
            }
            cues.push((cue, Vec::new()));
            open = Some(cues.len() - 1);
            continue;
        }
        if line.is_empty() {
            open = None;
            continue;
        }
        let Some(k) = open else { continue };
        // A number (SubRip's counter) right before the next timing line is not text: files that leave out the
        // blank lines would otherwise get "2" at the end of every line.
        if line.chars().all(|ch| ch.is_ascii_digit()) {
            if let Some(next) = lines[i + 1..].iter().map(|l| l.trim()).find(|l| !l.is_empty()) {
                if TIMES.is_match(next) {
                    open = None;
                    continue;
                }
            }
        }
        cues[k].1.push(raw.trim().to_string());
    }
    let mut out = Vec::with_capacity(cues.len());
    for (mut cue, raw) in cues {
        let mut joined = String::new();
        let mut styles = Vec::new();
        let mut top = cue.top;
        let mut st = StyleState::default();
        for l in &raw {
            if let Some(m) = AN.captures(l) {
                if let Ok(n) = m[1].parse::<u32>() {
                    // {\an7..9} = top; {\a5..11} (old SSA numbering) = top too
                    top = top || (7..=9).contains(&n) || (l.contains("{\\a") && !l.contains("{\\an") && (5..=11).contains(&n));
                }
            }
            let (t, s) = clean_line(l, joined.encode_utf16().count() as u32 + if joined.is_empty() { 0 } else { 1 }, &mut st);
            if t.is_empty() {
                continue;
            }
            if !joined.is_empty() {
                joined.push('\n');
            }
            joined.push_str(&t);
            styles.extend(s);
        }
        if joined.is_empty() {
            continue;
        }
        cue.text = joined;
        cue.styles = merge_styles(styles);
        cue.top = top;
        out.push(cue);
    }
    out.sort_by(|a, b| a.from.partial_cmp(&b.from).unwrap_or(std::cmp::Ordering::Equal));
    // repaired ends: the reading time, never past the next line's start
    for i in 0..out.len() {
        if out[i].to.is_nan() {
            let next = out.get(i + 1).map(|n| n.from).unwrap_or(f64::MAX);
            let mut to = out[i].from + reading_time(&out[i].text);
            if next > out[i].from {
                to = to.min(next);
            }
            out[i].to = to.max(out[i].from + 0.3);
        }
    }
    // the same line twice at the same time (files joined from two sources) shows once
    out.dedup_by(|b, a| a.text == b.text && (a.from - b.from).abs() < 0.001 && (a.to - b.to).abs() < 0.001);
    if broken_ends > 0 {
        notes.push(format!("{broken_ends} line(s) ended before they started: given their reading time"));
    }
    out
}

fn vtt_top(settings: &str) -> bool {
    for part in settings.split_whitespace() {
        if let Some(v) = part.strip_prefix("line:") {
            let v = v.split(',').next().unwrap_or("");
            if let Some(p) = v.strip_suffix('%') {
                if let Ok(p) = p.parse::<f64>() {
                    return p < 50.0;
                }
            } else if let Ok(n) = v.parse::<i64>() {
                return n >= 0; // a line number counted from the top
            }
        }
    }
    false
}

#[derive(Default, Clone)]
struct StyleState {
    italic: u32,
    bold: u32,
    underline: u32,
    colors: Vec<u32>,
}

/// One text line: tags out (keeping what they say about style), entities decoded. `base` = where this line will start
/// in the cue's text (UTF-16 units). Style opened on one line carries on to the next (SubRip does that).
fn clean_line(line: &str, base: u32, st: &mut StyleState) -> (String, Vec<Style>) {
    let mut out = String::new();
    let mut styles = Vec::new();
    let mut run_start = 0u32; // in out, UTF-16
    let mut pos = 0u32;
    let chars: Vec<char> = line.chars().collect();
    // (after the last } no code can end any more: a made-up line of thousands of { was searched to its end for each: C9)
    let last_close = chars.iter().rposition(|&x| x == '}').unwrap_or(0);
    let mut i = 0;
    let push_run = |styles: &mut Vec<Style>, st: &StyleState, from: u32, to: u32| {
        let color = st.colors.iter().rev().find(|&&c| c != u32::MAX).copied();
        if to > from && (st.italic > 0 || st.bold > 0 || st.underline > 0 || color.is_some()) {
            styles.push(Style { start: base + from, len: to - from, italic: st.italic > 0, bold: st.bold > 0, underline: st.underline > 0, color });
        }
    };
    while i < chars.len() {
        let c = chars[i];
        // <tag ...> (at most 40 characters inside, as 1.x)
        if c == '<' {
            // (only real formatting: "press <Enter> now" and "a < b > c" are text, and lost their words on the next
            // Save; code review, 21 Dec 2026)
            if let Some((len, tag)) = chars[i + 1..].iter().take(41).position(|&x| x == '>').map(|len| (len, chars[i + 1..i + 1 + len].iter().collect::<String>())).filter(|(_, t)| real_tag(t)) {
                push_run(&mut styles, st, run_start, pos);
                run_start = pos;
                apply_tag(&tag, st);
                i += len + 2;
                continue;
            }
        }
        // {\...} (SSA/ASS override codes inside SubRip)
        if c == '{' && chars.get(i + 1) == Some(&'\\') && i < last_close {
            if let Some(len) = chars[i + 1..].iter().position(|&x| x == '}') {
                let code: String = chars[i + 1..i + 1 + len].iter().collect();
                push_run(&mut styles, st, run_start, pos);
                run_start = pos;
                for part in code.split('\\').filter(|p| !p.is_empty()) {
                    match part {
                        "i1" => st.italic = 1,
                        "i0" => st.italic = 0,
                        "b1" => st.bold = 1,
                        "b0" => st.bold = 0,
                        "u1" => st.underline = 1,
                        "u0" => st.underline = 0,
                        _ => {}
                    }
                }
                i += len + 2;
                continue;
            }
        }
        // ASS line break / hard space written into SubRip
        if c == '\\' && matches!(chars.get(i + 1), Some('N') | Some('n')) {
            out.push(' ');
            pos += 1;
            i += 2;
            continue;
        }
        if c == '\\' && chars.get(i + 1) == Some(&'h') {
            out.push(' ');
            pos += 1;
            i += 2;
            continue;
        }
        if c == '&' {
            if let Some((ch, used)) = entity(&chars[i..]) {
                if let Some(ch) = ch {
                    out.push(ch);
                    pos += ch.len_utf16() as u32;
                }
                i += used;
                continue;
            }
        }
        out.push(c);
        pos += c.len_utf16() as u32;
        i += 1;
    }
    push_run(&mut styles, st, run_start, pos);
    // trim, moving the runs with the text
    let lead = out.chars().take_while(|c| c.is_whitespace()).map(|c| c.len_utf16() as u32).sum::<u32>();
    let trimmed = out.trim().to_string();
    let total = trimmed.encode_utf16().count() as u32;
    let styles = styles
        .into_iter()
        .filter_map(|mut s| {
            let a = (s.start - base).saturating_sub(lead).min(total);
            let b = (s.start - base + s.len).saturating_sub(lead).min(total);
            if b <= a {
                return None;
            }
            s.start = base + a;
            s.len = b - a;
            Some(s)
        })
        .collect();
    (trimmed, styles)
}

/// Is this what stands between < and > of subtitle formatting: SubRip's and WebVTT's tags (i, b, u, s, font, c.class,
/// v Name, lang, ruby, rt) with the HTML ones seen in files, or a karaoke time mark (<00:01.000>)?
fn real_tag(tag: &str) -> bool {
    let t = tag.strip_prefix('/').unwrap_or(tag);
    if tag.starts_with(|c: char| c.is_ascii_digit()) {
        return tag.contains(':') && tag.chars().all(|c| c.is_ascii_digit() || matches!(c, ':' | '.' | ','));
    }
    let name: String = t.chars().take_while(|c| !matches!(c, ' ' | '\t' | '.' | '/' | '=')).collect::<String>().to_ascii_lowercase();
    matches!(name.as_str(), "i" | "b" | "u" | "s" | "em" | "strong" | "strike" | "del" | "font" | "span" | "c" | "v" | "lang" | "ruby" | "rt" | "rp" | "br" | "p" | "div")
}

fn apply_tag(tag: &str, st: &mut StyleState) {
    let t = tag.trim();
    let closing = t.starts_with('/');
    let name: String = t.trim_start_matches('/').chars().take_while(|c| c.is_ascii_alphanumeric()).collect::<String>().to_ascii_lowercase();
    let dec = |v: &mut u32| *v = v.saturating_sub(1);
    match name.as_str() {
        "i" | "em" => if closing { dec(&mut st.italic) } else { st.italic += 1 },
        "b" | "strong" => if closing { dec(&mut st.bold) } else { st.bold += 1 },
        "u" => if closing { dec(&mut st.underline) } else { st.underline += 1 },
        "font" => {
            if closing {
                st.colors.pop();
            } else if let Some(c) = font_color(t) {
                st.colors.push(c);
            } else {
                st.colors.push(u32::MAX); // a font tag without a colour: keeps the stack even for its </font>
            }
        }
        "c" => {
            // VTT classes: <c.yellow.bg_black>
            if closing {
                st.colors.pop();
            } else {
                let col = t.split('.').skip(1).find_map(class_color);
                st.colors.push(col.unwrap_or(u32::MAX));
            }
        }
        _ => {} // <v Speaker>, <ruby>, <lang>, VTT time stamps <00:00:01.000>: dropped
    }
}

fn font_color(tag: &str) -> Option<u32> {
    let lower = tag.to_ascii_lowercase();
    let at = lower.find("color")?;
    let rest = &tag[at + 5..];
    let rest = rest.trim_start().strip_prefix('=')?.trim_start();
    let v: String = rest.trim_start_matches(['"', '\'']).chars().take_while(|c| !matches!(c, '"' | '\'' | ' ' | '>')).collect();
    if let Some(hex) = v.strip_prefix('#') {
        let hex: String = hex.chars().take(6).collect();
        if hex.len() == 6 {
            return u32::from_str_radix(&hex, 16).ok();
        }
        if hex.len() == 3 {
            let n = u32::from_str_radix(&hex, 16).ok()?;
            let (r, g, b) = ((n >> 8) & 15, (n >> 4) & 15, n & 15);
            return Some((r * 17) << 16 | (g * 17) << 8 | b * 17);
        }
        return None;
    }
    class_color(&v)
}

fn class_color(name: &str) -> Option<u32> {
    Some(match name.to_ascii_lowercase().as_str() {
        "white" => 0xFFFFFF,
        "lime" | "green" => 0x00FF00,
        "cyan" | "aqua" => 0x00FFFF,
        "red" => 0xFF0000,
        "yellow" => 0xFFFF00,
        "magenta" | "fuchsia" => 0xFF00FF,
        "blue" => 0x0000FF,
        "black" => 0x000000,
        "orange" => 0xFFA500,
        "gray" | "grey" => 0x808080,
        _ => return None,
    })
}

/// An HTML entity at the start of `s`: (the character, or None for an invisible one, characters used).
fn entity(s: &[char]) -> Option<(Option<char>, usize)> {
    let end = s.iter().take(12).position(|&c| c == ';')?;
    let name: String = s[1..end].iter().collect();
    let ch = match name.as_str() {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "nbsp" => Some('\u{a0}'),
        "lrm" | "rlm" | "zwj" | "zwnj" => None,
        "hellip" => Some('…'),
        "mdash" => Some('—'),
        "ndash" => Some('–'),
        "laquo" => Some('«'),
        "raquo" => Some('»'),
        n if n.starts_with("#x") || n.starts_with("#X") => Some(char::from_u32(u32::from_str_radix(&n[2..], 16).ok()?)?),
        n if n.starts_with('#') => Some(char::from_u32(n[1..].parse().ok()?)?),
        _ => return None,
    };
    Some((ch, end + 1))
}

fn merge_styles(mut s: Vec<Style>) -> Vec<Style> {
    s.retain(|x| x.len > 0);
    let mut out: Vec<Style> = Vec::new();
    for x in s {
        if let Some(l) = out.last_mut() {
            if l.start + l.len == x.start && l.italic == x.italic && l.bold == x.bold && l.underline == x.underline && l.color == x.color {
                l.len += x.len;
                continue;
            }
        }
        out.push(x);
    }
    out
}

// ---------------------------------------------------------------- bytes to text

/// Reads a subtitle file: UTF-8 (with or without a mark), UTF-16 (mark, or the zeros say so), else the code page
/// the bytes fit best (this PC's own, or Cyrillic / Central European / Western when this PC's turns them into
/// nonsense: 1.x took the PC's code page only).
pub fn load(path: &Path) -> Result<Loaded, String> {
    let meta = std::fs::metadata(path).map_err(|e| plain_io(&e))?;
    if meta.len() > MAX_BYTES {
        return Err("That file is too big to be a subtitle file.".into());
    }
    let bytes = std::fs::read(path).map_err(|e| plain_io(&e))?;
    Ok(load_bytes(&bytes))
}

pub fn load_bytes(bytes: &[u8]) -> Loaded {
    let (text, encoding) = decode(bytes);
    let mut notes = Vec::new();
    let cues = parse_noted(&text, &mut notes);
    Loaded { cues, encoding, notes }
}

fn plain_io(e: &std::io::Error) -> String {
    match e.kind() {
        std::io::ErrorKind::NotFound => "That file isn't there anymore.".into(),
        std::io::ErrorKind::PermissionDenied => "Windows doesn't let FastViewer read that file.".into(),
        _ => format!("Couldn't read that file ({e})."),
    }
}

pub fn decode(bytes: &[u8]) -> (String, String) {
    if bytes.len() >= 2 && bytes[0] == 0xFF && bytes[1] == 0xFE {
        return (utf16(&bytes[2..], false), "utf-16le".into());
    }
    if bytes.len() >= 2 && bytes[0] == 0xFE && bytes[1] == 0xFF {
        return (utf16(&bytes[2..], true), "utf-16be".into());
    }
    if bytes.len() >= 3 && bytes[..3] == [0xEF, 0xBB, 0xBF] {
        return (String::from_utf8_lossy(&bytes[3..]).into_owned(), "utf-8 (mark)".into());
    }
    // UTF-16 without a mark: every other byte zero in ASCII text
    if bytes.len() >= 8 {
        let n = bytes.len().min(4000) & !1;
        let even = bytes[..n].iter().step_by(2).filter(|&&b| b == 0).count();
        let odd = bytes[1..n].iter().step_by(2).filter(|&&b| b == 0).count();
        if odd > n / 4 && even < n / 50 {
            return (utf16(bytes, false), "utf-16le".into());
        }
        if even > n / 4 && odd < n / 50 {
            return (utf16(bytes, true), "utf-16be".into());
        }
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        return (s.to_string(), "utf-8".into());
    }
    let acp = unsafe { windows::Win32::Globalization::GetACP() };
    let mut best: Option<(i64, u32, String)> = None;
    for cp in [acp, 1251, 1250, 1252, 1253, 1254, 1257, 866, 28592] {
        if best.as_ref().is_some_and(|b| b.1 == cp) {
            continue;
        }
        let Some(t) = code_page(bytes, cp) else { continue };
        let score = plausibility(&t) + if cp == acp { 5 } else { 0 };
        if best.as_ref().is_none_or(|b| score > b.0) {
            best = Some((score, cp, t));
        }
    }
    match best {
        Some((_, cp, t)) => (t, format!("windows-{cp}")),
        None => (String::from_utf8_lossy(bytes).into_owned(), "utf-8 (damaged)".into()),
    }
}

fn utf16(b: &[u8], be: bool) -> String {
    let units: Vec<u16> = b.chunks_exact(2).map(|c| if be { u16::from_be_bytes([c[0], c[1]]) } else { u16::from_le_bytes([c[0], c[1]]) }).collect();
    String::from_utf16_lossy(&units)
}

fn code_page(bytes: &[u8], cp: u32) -> Option<String> {
    use windows::Win32::Globalization::*;
    unsafe {
        let n = MultiByteToWideChar(cp, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, None);
        if n <= 0 {
            return None;
        }
        let mut w = vec![0u16; n as usize];
        let got = MultiByteToWideChar(cp, MULTI_BYTE_TO_WIDE_CHAR_FLAGS(0), bytes, Some(&mut w));
        if got <= 0 {
            return None;
        }
        w.truncate(got as usize);
        Some(String::from_utf16_lossy(&w))
    }
}

/// How much a decoding looks like real words, word by word: a Cyrillic or Greek word made of its own letters counts
/// up; a Latin word with a few accented letters counts up a little, one made mostly of accented letters ("Ïðèâåò":
/// Russian read as Western) counts down; mixed scripts inside a word, control characters and symbols where
/// letters should be count down.
fn plausibility(t: &str) -> i64 {
    fn script(c: char) -> u8 {
        match c as u32 {
            0x41..=0x5A | 0x61..=0x7A | 0xC0..=0x24F => 1,
            0x370..=0x3FF => 2,
            0x400..=0x4FF => 3,
            _ if c.is_alphabetic() => 4,
            _ => 0,
        }
    }
    fn judge(w: &mut Vec<char>, score: &mut i64) {
        if w.is_empty() {
            return;
        }
        let n = w.len() as i64;
        let high = w.iter().filter(|c| (**c as u32) >= 0x80).count() as i64;
        if high > 0 {
            let first = script(w[0]);
            let same = w.iter().all(|c| script(*c) == first);
            *score += if !same {
                -2 * n
            } else if first == 1 {
                if high * 2 > n && n >= 3 { -n } else { high }
            } else {
                n
            };
        }
        w.clear();
    }
    let mut score = 0i64;
    let mut word: Vec<char> = Vec::new();
    for c in t.chars() {
        if c.is_alphabetic() {
            word.push(c);
            continue;
        }
        judge(&mut word, &mut score);
        if (c as u32) >= 0x80 && !c.is_whitespace() && !"«»„“”‘’–—…•€№°".contains(c) {
            score -= 3; // a symbol where a letter should be
        }
        if (0x80..0xA0).contains(&(c as u32)) || c == '\u{fffd}' {
            score -= 10;
        }
    }
    judge(&mut word, &mut score);
    score
}

// ---------------------------------------------------------------- writing and finding

fn stamp(secs: f64, sep: char) -> String {
    let ms = (secs.max(0.0) * 1000.0).round() as u64;
    format!("{:02}:{:02}:{:02}{}{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, sep, ms % 1000)
}

/// SubRip text exactly as 1.x writes it (CRLF; write it with a UTF-8 mark: `write_srt`).
/// A line's text as a file takes it: no empty lines inside (an empty line ends the line's block in .srt and .vtt:
/// what came after it was lost or read as a broken block. Enter twice in the editor's text box did that; 20 Dec).
pub fn block_text(t: &str) -> String {
    t.lines().map(|l| l.trim_end()).filter(|l| !l.trim().is_empty()).collect::<Vec<_>>().join("\r\n")
}

/// Tests' control: files written as before 20 Dec 2026 (plain text, every style lost).
pub static PLAIN_WRITE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// A line's text for a file WITH its styles as tags (20 Dec 2026: the editor's Save wrote plain text, so every
/// <i>, <b> and colour of a file saved over was lost, also in the lines nobody touched). Tags are closed at each
/// text line's end and opened again on the next. `vtt`: a named colour as WebVTT's <c.name>; any other colour, and
/// every colour in .srt, as <font color="#rrggbb">. Empty text lines are left out as in `block_text`.
pub fn styled_block(c: &Cue, vtt: bool) -> String {
    if c.styles.is_empty() || PLAIN_WRITE.load(std::sync::atomic::Ordering::Relaxed) {
        return block_text(&c.text);
    }
    let name = |col: u32| ["white", "lime", "cyan", "red", "yellow", "magenta", "blue", "black"].into_iter().find(|n| class_color(n) == Some(col));
    let mut out: Vec<String> = Vec::new();
    let mut at = 0u32; // UTF-16 units before this text line
    for line in c.text.split('\n') {
        let units: Vec<u16> = line.encode_utf16().collect();
        let (a, b) = (at, at + units.len() as u32);
        at = b + 1;
        if line.trim().is_empty() {
            continue;
        }
        // the places where the style changes inside this line
        let mut cuts: Vec<u32> = vec![a, b];
        for s in &c.styles {
            for x in [s.start, s.start + s.len] {
                if x > a && x < b {
                    cuts.push(x);
                }
            }
        }
        cuts.sort_unstable();
        cuts.dedup();
        let mut text = String::new();
        for w in cuts.windows(2) {
            let piece = String::from_utf16_lossy(&units[(w[0] - a) as usize..(w[1] - a) as usize]);
            let st = c.styles.iter().find(|s| s.start <= w[0] && s.start + s.len >= w[1]);
            match st {
                Some(s) if !piece.trim().is_empty() => {
                    let mut open = String::new();
                    let mut close = String::new();
                    if let Some(col) = s.color {
                        match name(col).filter(|_| vtt) {
                            Some(n) => {
                                open += &format!("<c.{n}>");
                                close = "</c>".to_string() + &close;
                            }
                            None => {
                                open += &format!("<font color=\"#{col:06x}\">");
                                close = "</font>".to_string() + &close;
                            }
                        }
                    }
                    for (on, t) in [(s.bold, "b"), (s.italic, "i"), (s.underline, "u")] {
                        if on {
                            open += &format!("<{t}>");
                            close = format!("</{t}>") + &close;
                        }
                    }
                    text += &format!("{open}{piece}{close}");
                }
                _ => text += &piece,
            }
        }
        out.push(text.trim_end().to_string());
    }
    out.join("\r\n")
}

/// The styles of a line whose text was edited, moved to the new text: what stands before and after the changed
/// part keeps its styles where they are; a style that reached into the changed part covers the new words there.
/// (The editor threw every style of an edited line away.) Counted in UTF-16 units, as `Style` is.
pub fn remap_styles(old: &str, new: &str, styles: &[Style]) -> Vec<Style> {
    if styles.is_empty() {
        return Vec::new();
    }
    let (o, n): (Vec<u16>, Vec<u16>) = (old.encode_utf16().collect(), new.encode_utf16().collect());
    let pre = o.iter().zip(n.iter()).take_while(|(a, b)| a == b).count();
    let suf = o[pre..].iter().rev().zip(n[pre..].iter().rev()).take_while(|(a, b)| a == b).count();
    let (old_end, new_end) = ((o.len() - suf) as i64, (n.len() - suf) as i64);
    let shift = n.len() as i64 - o.len() as i64;
    let pre = pre as i64;
    let mut out = Vec::new();
    for s in styles {
        let (a, b) = (s.start as i64, (s.start + s.len) as i64);
        let a2 = if a <= pre { a } else if a >= old_end { a + shift } else { pre };
        let b2 = if b <= pre { b } else if b >= old_end { b + shift } else { new_end };
        let (a2, b2) = (a2.clamp(0, n.len() as i64), b2.clamp(0, n.len() as i64));
        if b2 > a2 {
            out.push(Style { start: a2 as u32, len: (b2 - a2) as u32, ..*s });
        }
    }
    merge_styles(out)
}

pub fn to_srt(cues: &[Cue]) -> String {
    let mut s = String::new();
    for (n, c) in cues.iter().enumerate() {
        s += &format!("{}\r\n{} --> {}\r\n{}\r\n\r\n", n + 1, stamp(c.from, ','), stamp(c.to, ','), format!("{}{}", if c.top && !PLAIN_WRITE.load(std::sync::atomic::Ordering::Relaxed) { "{\\an8}" } else { "" }, styled_block(c, false)));
    }
    s
}

/// The English lines as their own SubRip text (only lines that have English).
pub fn english_srt(cues: &[Cue]) -> String {
    let en: Vec<Cue> = cues.iter().filter_map(|c| c.en.as_ref().filter(|e| !e.is_empty()).map(|e| Cue { from: c.from, to: c.to, text: e.clone(), ..Default::default() })).collect();
    to_srt(&en)
}

pub fn to_vtt(cues: &[Cue]) -> String {
    let mut s = String::from("WEBVTT\r\n\r\n");
    for c in cues {
        s += &format!("{} --> {}{}\r\n{}\r\n\r\n", stamp(c.from, '.'), stamp(c.to, '.'), if c.top { " line:0" } else { "" }, styled_block(c, true));
    }
    s
}

/// Writes SubRip with a UTF-8 mark (what 1.x writes), through a temporary file so a reader never sees half of it.
pub fn write_srt(path: &Path, cues: &[Cue]) -> Result<(), String> {
    write_text(path, &to_srt(cues))
}

pub fn write_text(path: &Path, text: &str) -> Result<(), String> {
    if let Some(d) = path.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let tmp = path.with_extension("fvsubs.tmp");
    let mut bytes = vec![0xEF, 0xBB, 0xBF];
    bytes.extend_from_slice(text.as_bytes());
    std::fs::write(&tmp, &bytes).map_err(|e| format!("The file couldn't be written ({e})."))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("The file couldn't be written ({e}).")
    })
}

/// Subtitle files that belong to a video, best first (1.x's rule): "video.srt", "video.vtt", else
/// "video.<anything>.srt" (a language), then ".vtt", each group by name.
pub fn beside(video: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    let (Some(dir), Some(stem)) = (video.parent(), video.file_stem().map(|s| s.to_string_lossy().to_string())) else { return found };
    for ext in ["srt", "vtt"] {
        let exact = dir.join(format!("{stem}.{ext}"));
        if exact.is_file() {
            found.push(exact);
        }
    }
    if !found.is_empty() {
        return found;
    }
    let Ok(rd) = std::fs::read_dir(dir) else { return found };
    let names: Vec<String> = rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect();
    let low_stem = format!("{}.", stem.to_lowercase());
    for ext in [".srt", ".vtt"] {
        let mut group: Vec<&String> = names
            .iter()
            .filter(|n| {
                let l = n.to_lowercase();
                l.starts_with(&low_stem) && l.ends_with(ext) && l.len() > low_stem.len() + ext.len()
            })
            .collect();
        group.sort_by_key(|n| n.to_lowercase());
        found.extend(group.into_iter().map(|n| dir.join(n)));
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_line_inside_a_line() {
        let cues = vec![Cue { from: 1.0, to: 2.0, text: "One\n\n  \nTwo".into(), ..Default::default() }, Cue { from: 3.0, to: 4.0, text: "Three".into(), ..Default::default() }];
        for text in [to_srt(&cues), to_vtt(&cues)] {
            let back = parse(&text);
            assert_eq!(back.len(), 2, "{text:?}");
            assert_eq!(back[0].text, "One\nTwo");
            assert_eq!(back[1].text, "Three");
        }
    }

    /// 20 Dec 2026: a file read and written back keeps its italics, bold, underline, colours and top position.
    #[test]
    fn text_between_angle_brackets_stays() {
        for t in ["I <3 you", "a < b > c", "press <Enter> now", "Tom <Jerry> & Co", "x <> y", "<unk>", "5 <10:30 pm> 6"] {
            for vtt in [false, true] {
                let mut c = parse("1\r\n00:00:01,000 --> 00:00:02,000\r\nx\r\n")[0].clone();
                c.text = t.into();
                let file = if vtt { to_vtt(&[c]) } else { to_srt(&[c]) };
                assert_eq!(parse(&file)[0].text, t, "vtt {vtt}: {file}");
            }
        }
        for (t, want) in [("<i>a</i> <B>b</B>", "a b"), ("<font color=\"#ff0000\">r</font>ed", "red"), ("<c.yellow.bg_blue>y</c>", "y"), ("<v Bob>Hi</v>", "Hi"), ("<00:00:01.500>one <00:01.900>two", "one two"), ("a<br/>b", "ab"), ("<lang en>x</lang>", "x")] {
            assert_eq!(parse(&format!("1\r\n00:00:01,000 --> 00:00:02,000\r\n{t}\r\n"))[0].text, want, "{t}");
        }
    }

    #[test]
    fn styles_survive_a_save() {
        let src = "1\r\n00:00:01,000 --> 00:00:02,000\r\nHello <i>there</i> you\r\n<b>second</b> line\r\n\r\n2\r\n00:00:03,000 --> 00:00:04,000\r\n{\\an8}<font color=\"#ffff00\">Yellow <u>under</u></font> end\r\n\r\n3\r\n00:00:05,000 --> 00:00:06,000\r\nplain\r\n";
        let cues = parse(src);
        assert_eq!(cues.len(), 3);
        assert!(!cues[0].styles.is_empty() && cues[1].top);
        for vtt in [false, true] {
            let text = if vtt { to_vtt(&cues) } else { to_srt(&cues) };
            let back = parse(&text);
            assert_eq!(back.len(), 3, "{text}");
            for (a, b) in cues.iter().zip(back.iter()) {
                assert_eq!(a.text, b.text, "{text}");
                assert_eq!(a.styles, b.styles, "{text}");
                assert_eq!(a.top, b.top, "{text}");
            }
        }
        assert!(to_srt(&cues).contains("<i>there</i>"));
        assert!(to_vtt(&cues).contains("<c.yellow>"));
        // the control: as it was, the styles are gone
        PLAIN_WRITE.store(true, std::sync::atomic::Ordering::Relaxed);
        let plain = parse(&to_srt(&cues));
        PLAIN_WRITE.store(false, std::sync::atomic::Ordering::Relaxed);
        assert!(plain.iter().all(|c| c.styles.is_empty()) && !plain[1].top);
    }

    #[test]
    fn styles_follow_an_edit() {
        let c = &parse("1\r\n00:00:01,000 --> 00:00:02,000\r\nHello <i>there</i> you\r\n")[0];
        let it = |text: &str, st: &[Style]| -> Vec<String> { st.iter().map(|s| String::from_utf16_lossy(&text.encode_utf16().collect::<Vec<_>>()[s.start as usize..(s.start + s.len) as usize])).collect() };
        // a word changed before the italic part: it moves along
        let n = "Hi <there> you".replace(['<', '>'], "");
        assert_eq!(it(&n, &remap_styles(&c.text, &n, &c.styles)), ["there"]);
        // typing inside the italic word keeps it italic
        assert_eq!(it("Hello theeere you", &remap_styles(&c.text, "Hello theeere you", &c.styles)), ["theeere"]);
        // words added after it: untouched
        assert_eq!(it("Hello there you all", &remap_styles(&c.text, "Hello there you all", &c.styles)), ["there"]);
        // the italic word deleted: its style goes with it
        assert!(remap_styles(&c.text, "Hello you", &c.styles).iter().all(|s| s.len <= 1));
        // everything replaced: nothing left to keep, and nothing out of range
        let all = remap_styles(&c.text, "x", &c.styles);
        assert!(all.iter().all(|s| s.start + s.len <= 1));
        // non-ASCII before it (UTF-16 units)
        let c2 = &parse("1\r\n00:00:01,000 --> 00:00:02,000\r\nПривет <i>мир</i>\r\n")[0];
        assert_eq!(it("Привет, мир", &remap_styles(&c2.text, "Привет, мир", &c2.styles)), ["мир"]);
    }

    #[test]
    fn plain_srt() {
        let c = parse("1\r\n00:00:01,000 --> 00:00:02,500\r\nHello <i>there</i>\r\n\r\n2\r\n00:00:03.5 --> 00:00:04\r\nA &amp; B\r\n");
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].text, "Hello there");
        assert_eq!(c[0].styles, vec![Style { start: 6, len: 5, italic: true, ..Default::default() }]);
        assert_eq!(c[1].from, 3.5);
        assert_eq!(c[1].text, "A & B");
    }

    #[test]
    fn no_blank_lines() {
        let c = parse("1\n00:00:01,000 --> 00:00:02,000\nOne\n2\n00:00:03,000 --> 00:00:04,000\nTwo\n");
        assert_eq!(c.len(), 2);
        assert_eq!(c[0].text, "One");
    }

    #[test]
    fn vtt() {
        let c = parse("WEBVTT\n\nNOTE a note\n\nSTYLE\n::cue { color: red }\n\nid1\n00:01.000 --> 00:02.000 line:0 align:center\n<v Bob><c.yellow>Hi</c> <00:00:01.500>you\n");
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].text, "Hi you");
        assert!(c[0].top);
        assert_eq!(c[0].styles[0].color, Some(0xFFFF00));
    }
}
