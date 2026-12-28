// Text subtitles and chapters that are INSIDE a video (beta.7): Matroska (.mkv, .webm) and MP4 (.mp4, .m4v, .mov).
//
// `look` reads only the file's descriptions (a few kilobytes at its start and end): which text subtitles there are,
// and the chapters. `read_track` reads one subtitle track's lines. In Matroska the index at the file's end usually
// says where every line is (mkvmerge and ffmpeg both write it), which takes milliseconds; a file without that is walked
// block by block, headers only, starting at the place being watched, and the lines are handed over as they are found.
// In MP4 the tables say where every line is.
//
// Lines go through `subs::parse` like those of a .srt, so tags, colours, broken ends and doubled lines are treated the
// same. ASS / SSA is shown as plain text (its italics are kept). Picture subtitles (Blu-ray, DVD) are left alone.
use crate::mp4::{self, be16, be32, be64, boxes, child};
use crate::subs::{self, Cue};
use std::collections::HashSet;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct TextTrack {
    /// What `read_track` and `Source::Inside` know it by: Matroska's track number, MP4's track id.
    pub id: u64,
    /// "en", "ru", "nl"...; empty when the file doesn't say.
    pub lang: String,
    /// The name its maker gave it ("SDH", "Forced"), or empty.
    pub name: String,
    pub default: bool,
    /// Only for the parts in another language than the film's: never shown by itself.
    pub forced: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Chapter {
    pub at: f64,
    /// (language, name): the first is the file's own first; may be empty.
    pub names: Vec<(String, String)>,
}

impl Chapter {
    /// Its name in this language when the file has it, else the first.
    pub fn name(&self, lang: &str) -> &str {
        self.names.iter().find(|n| n.0 == lang).or(self.names.first()).map(|n| n.1.as_str()).unwrap_or("")
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Inside {
    pub tracks: Vec<TextTrack>,
    pub chapters: Vec<Chapter>,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Mkv,
    Mp4,
    Other,
}

fn kind_of(p: &Path) -> Kind {
    let mut h = [0u8; 12];
    let Ok(mut f) = File::open(p) else { return Kind::Other };
    if f.read_exact(&mut h).is_err() {
        return Kind::Other;
    }
    if h[..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        return Kind::Mkv;
    }
    if matches!(&h[4..8], b"ftyp" | b"moov" | b"mdat" | b"free" | b"wide" | b"skip" | b"styp") { Kind::Mp4 } else { Kind::Other }
}

/// The text subtitles and chapters of a video. Quick, but it reads the file: off the UI thread.
pub fn look(video: &Path) -> Inside {
    let mut r = match kind_of(video) {
        Kind::Mkv => Mkv::open(video).map(|mut m| m.inside()).unwrap_or_default(),
        Kind::Mp4 => mp4_look(video).unwrap_or_default(),
        Kind::Other => Inside::default(),
    };
    r.chapters.retain(|c| c.at.is_finite() && c.at >= 0.0);
    r.chapters.sort_by(|a, b| a.at.total_cmp(&b.at));
    r.chapters.dedup_by(|b, a| (a.at - b.at).abs() < 0.01);
    // (one chapter at the start is the whole video: nothing to mark)
    if r.chapters.len() == 1 && r.chapters[0].at < 1.0 {
        r.chapters.clear();
    }
    r
}

/// One track's lines, in order. `near`: the place being watched (a file that has to be walked is walked from there).
/// `part` gets the lines so far now and then while walking, and says whether to go on.
pub fn read_track(video: &Path, id: u64, near: f64, cancel: &AtomicBool, part: &mut dyn FnMut(&[Cue]) -> bool) -> Option<Vec<Cue>> {
    let v = match kind_of(video) {
        Kind::Mkv => Mkv::open(video)?.read(id, near, cancel, part)?,
        Kind::Mp4 => mp4_read(video, id, cancel)?,
        Kind::Other => return None,
    };
    (!cancel.load(Ordering::Relaxed)).then_some(v)
}

/// Which track shows by itself: the language picked last, the app's language, the file's own choice, English, the
/// first. Never one for foreign parts only.
pub fn best<'a>(tracks: &'a [TextTrack], wanted: &[&str]) -> Option<&'a TextTrack> {
    let v: Vec<&TextTrack> = tracks.iter().filter(|t| !t.forced).collect();
    // (among several of one language, the plain one before "SDH" and "Commentary")
    let of = |l: &str| v.iter().filter(|t| !l.is_empty() && t.lang == l).min_by_key(|t| special(&t.name)).copied();
    wanted.iter().find_map(|l| of(l)).or_else(|| v.iter().find(|t| t.default && !special(&t.name)).copied()).or_else(|| of("en")).or(v.first().copied())
}

fn special(name: &str) -> bool {
    let n = name.to_lowercase();
    ["sdh", "commentary", "hearing", "songs", "signs", "[cc]"].iter().any(|w| n.contains(w))
}

/// "eng", "en-US", "en" -> "en"; unknown -> "".
pub fn lang2(code: &str) -> String {
    let c = code.trim().to_lowercase();
    let c = c.split(['-', '_']).next().unwrap_or("");
    const L: &[(&str, &str)] = &[
        ("eng", "en"), ("rus", "ru"), ("dut", "nl"), ("nld", "nl"), ("ger", "de"), ("deu", "de"), ("fre", "fr"), ("fra", "fr"), ("spa", "es"), ("ita", "it"),
        ("por", "pt"), ("jpn", "ja"), ("chi", "zh"), ("zho", "zh"), ("kor", "ko"), ("pol", "pl"), ("ukr", "uk"), ("swe", "sv"), ("nor", "no"), ("nob", "nb"),
        ("nno", "nn"), ("dan", "da"), ("fin", "fi"), ("tur", "tr"), ("ara", "ar"), ("heb", "he"), ("cze", "cs"), ("ces", "cs"), ("hun", "hu"), ("rum", "ro"),
        ("ron", "ro"), ("gre", "el"), ("ell", "el"), ("bul", "bg"), ("hrv", "hr"), ("srp", "sr"), ("slv", "sl"), ("slo", "sk"), ("slk", "sk"), ("est", "et"),
        ("lav", "lv"), ("lit", "lt"), ("hin", "hi"), ("tha", "th"), ("vie", "vi"), ("ind", "id"), ("may", "ms"), ("msa", "ms"), ("per", "fa"), ("fas", "fa"),
        ("ice", "is"), ("isl", "is"), ("bel", "be"), ("kaz", "kk"), ("geo", "ka"), ("kat", "ka"), ("arm", "hy"), ("hye", "hy"), ("cat", "ca"), ("baq", "eu"),
        ("eus", "eu"), ("glg", "gl"), ("tam", "ta"), ("tel", "te"), ("ben", "bn"), ("urd", "ur"), ("mac", "mk"), ("mkd", "mk"), ("alb", "sq"), ("sqi", "sq"),
        ("fil", "fil"), ("mal", "ml"), ("kan", "kn"), ("mar", "mr"), ("aze", "az"), ("uzb", "uz"), ("bos", "bs"), ("wel", "cy"), ("cym", "cy"), ("gle", "ga"),
    ];
    if let Some(l) = L.iter().find(|l| l.0 == c) {
        return l.1.into();
    }
    if c.len() == 2 && c.bytes().all(|b| b.is_ascii_lowercase()) { c.into() } else { String::new() }
}

// ---------------------------------------------------------------------- lines

/// Lines on their way to `subs::parse`: (from, to or NaN, raw text).
type Raw = (f64, f64, String);

fn stamp(s: f64) -> String {
    let ms = (s.max(0.0) * 1000.0).round() as u64;
    format!("{}:{:02}:{:02}.{:03}", ms / 3_600_000, ms / 60_000 % 60, ms / 1000 % 60, ms % 1000)
}

/// Through the .srt reader, so every rule there holds here too.
fn to_cues(raw: &[Raw]) -> Vec<Cue> {
    let mut s = String::with_capacity(raw.len() * 80);
    for (i, (from, to, text)) in raw.iter().enumerate() {
        // (no end: the reader gives a line its reading time, never past the next one)
        let to = if to.is_finite() { *to } else { *from };
        s.push_str(&format!("{}\n{} --> {}\n", i + 1, stamp(*from), stamp(to)));
        for l in text.split(['\n', '\r']).map(str::trim).filter(|l| !l.is_empty() && !l.contains("-->")) {
            s.push_str(l);
            s.push('\n');
        }
        s.push('\n');
    }
    subs::parse(&s)
}

/// An ASS / SSA line's words with only what `subs::parse` knows ({\i1}, {\b1}, {\an8}); None: a drawing.
/// The second answer: it is put at a place of its own (a sign in the picture, lyrics).
fn ass_text(t: &str) -> Option<(String, bool)> {
    let mut out = String::new();
    let mut placed = false;
    let mut top = false;
    let mut rest = t;
    while let Some(a) = rest.find('{') {
        out.push_str(&rest[..a]);
        let Some(b) = rest[a..].find('}') else {
            rest = &rest[a..];
            break;
        };
        for code in rest[a + 1..a + b].split('\\').skip(1).map(str::trim) {
            match code {
                "i1" | "i0" | "u1" | "u0" | "b1" | "b0" => out.push_str(&format!("{{\\{code}}}")),
                "an7" | "an8" | "an9" => top = true,
                _ if code.starts_with("pos") || code.starts_with("move") => placed = true,
                _ if code.starts_with('p') && code[1..].parse::<u32>().is_ok_and(|n| n > 0) => return None,
                _ => {}
            }
        }
        rest = &rest[a + b + 1..];
    }
    out.push_str(rest);
    let out = out.replace("\\N", "\n").replace("\\n", "\n").replace("\\h", " ");
    Some((if top { format!("{{\\an8}}{out}") } else { out }, placed))
}

/// ASS lines: signs that have their own place in the picture would stand among the dialogue without it, so they go
/// (unless that is all there is); the same words in several layers count once.
fn ass_tidy(raw: Vec<(Raw, bool)>) -> Vec<Raw> {
    let placed = raw.iter().filter(|r| r.1).count();
    let all = placed * 2 > raw.len();
    let mut seen = HashSet::new();
    raw.into_iter()
        .filter(|r| all || !r.1)
        .map(|r| r.0)
        .filter(|r| seen.insert(((r.0 * 100.0).round() as i64, r.2.clone())))
        .collect()
}

/// A WebVTT cue's voice and class tags that `subs::parse` may not know are left to it; only entities matter here.
fn is_blank(t: &str) -> bool {
    t.chars().all(|c| c.is_whitespace() || c == '\0' || c == '\u{feff}' || c == '\u{200b}')
}

// ---------------------------------------------------------------------- Matroska

/// The file through a small window: headers side by side cost one read.
struct Rd {
    f: File,
    len: u64,
    at: u64,
    buf: Vec<u8>,
    win: usize,
}

impl Rd {
    fn new(f: File) -> Option<Rd> {
        let len = f.metadata().ok()?.len();
        Some(Rd { f, len, at: 0, buf: Vec::new(), win: 32 * 1024 })
    }
    fn get(&mut self, at: u64, n: usize) -> Option<&[u8]> {
        if at.checked_add(n as u64)? > self.len {
            return None;
        }
        if at < self.at || at + n as u64 > self.at + self.buf.len() as u64 {
            let want = n.max(self.win).min((self.len - at) as usize);
            self.buf.resize(want, 0);
            self.at = at;
            let ok = self.f.seek(SeekFrom::Start(at)).is_ok() && self.f.read_exact(&mut self.buf).is_ok();
            if !ok {
                self.buf.clear();
                return None;
            }
        }
        let i = (at - self.at) as usize;
        Some(&self.buf[i..i + n])
    }
    /// An element's head at `at`: (id, where its body starts, its size; None = not said).
    fn head(&mut self, at: u64) -> Option<(u32, u64, Option<u64>)> {
        let n = (self.len.checked_sub(at)?).min(12) as usize;
        let b = self.get(at, n)?;
        let (id, il) = vint(b, true)?;
        let (size, sl) = vint(b.get(il..)?, false)?;
        let unknown = size == (1u64 << (7 * sl)) - 1;
        Some((u32::try_from(id).ok()?, at + (il + sl) as u64, if unknown { None } else { Some(size) }))
    }
    fn body(&mut self, at: u64, size: Option<u64>, most: u64) -> Option<Vec<u8>> {
        let s = size.filter(|s| *s <= most)?;
        Some(self.get(at, s as usize)?.to_vec())
    }
}

/// A variable length number: (value, bytes). An id keeps its length bits.
fn vint(b: &[u8], id: bool) -> Option<(u64, usize)> {
    let f = *b.first()?;
    let n = f.leading_zeros() as usize + 1;
    if n > 8 || (id && n > 4) || b.len() < n {
        return None;
    }
    let mut v = if id { f as u64 } else { f as u64 & ((1u64 << (8 - n)) - 1) };
    for x in &b[1..n] {
        v = v << 8 | *x as u64;
    }
    Some((v, n))
}

/// The elements in a body kept in memory: (id, body).
fn elems(b: &[u8]) -> Vec<(u32, &[u8])> {
    let mut v = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let Some((id, a)) = vint(&b[i..], true) else { break };
        let Some((size, c)) = vint(&b[i + a..], false) else { break };
        let from = i + a + c;
        let unknown = size == (1u64 << (7 * c)) - 1;
        let to = if unknown { b.len() } else { from.saturating_add(size as usize).min(b.len()) };
        v.push((id as u32, &b[from..to]));
        i = to;
    }
    v
}

fn uint(b: &[u8]) -> u64 {
    b.iter().take(8).fold(0, |v, x| v << 8 | *x as u64)
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).trim_end_matches('\0').trim().to_string()
}

const SEGMENT: u32 = 0x18538067;
const SEEKHEAD: u32 = 0x114D9B74;
const INFO: u32 = 0x1549A966;
const TRACKS: u32 = 0x1654AE6B;
const CHAPTERS: u32 = 0x1043A770;
const CUES: u32 = 0x1C53BB6B;
const TAGS: u32 = 0x1254C367;
const CLUSTER: u32 = 0x1F43B675;

#[derive(Clone, Copy, PartialEq)]
enum Words {
    Plain,
    Ass,
    Vtt,
}

struct MkvTrack {
    t: TextTrack,
    uid: u64,
    words: Words,
    /// Content compression: zlib, or bytes taken off every block's front.
    zlib: bool,
    front: Vec<u8>,
    /// Seconds, when every block lasts the same.
    lasts: Option<f64>,
}

struct Mkv {
    r: Rd,
    /// Where the segment's body starts and ends.
    base: u64,
    end: u64,
    scale: f64,
    tracks: Vec<MkvTrack>,
    first_cluster: Option<u64>,
    /// Where the top elements are (from the seek heads).
    at: Vec<(u32, u64)>,
}

impl Mkv {
    fn open(p: &Path) -> Option<Mkv> {
        let mut r = Rd::new(File::open(p).ok()?)?;
        let (_, b, s) = r.head(0)?;
        let mut at = b + s?;
        // (something else may stand between the header and the segment)
        let (base, end) = loop {
            let (id, b, s) = r.head(at)?;
            if id == SEGMENT {
                break (b, s.map(|s| b.saturating_add(s)).unwrap_or(r.len).min(r.len));
            }
            at = b + s?;
        };
        let mut m = Mkv { r, base, end, scale: 1e-3, tracks: Vec::new(), first_cluster: None, at: Vec::new() };
        let mut at = base;
        let mut heads = Vec::new();
        for _ in 0..64 {
            if at >= end {
                break;
            }
            let Some((id, b, s)) = m.r.head(at) else { break };
            match id {
                CLUSTER => {
                    m.first_cluster = Some(at);
                    break;
                }
                SEEKHEAD => heads.push(at),
                _ => m.at.push((id, at)),
            }
            let Some(s) = s else { break };
            at = b + s;
        }
        // a seek head may point at another one at the end
        let mut i = 0;
        while i < heads.len() && i < 4 {
            let h = heads[i];
            i += 1;
            let Some((SEEKHEAD, b, s)) = m.r.head(h) else { continue };
            let Some(body) = m.r.body(b, s, 1 << 20) else { continue };
            for (_, e) in elems(&body).into_iter().filter(|e| e.0 == 0x4DBB) {
                let (mut id, mut pos) = (0, None);
                for (k, v) in elems(e) {
                    match k {
                        0x53AB => id = uint(v) as u32,
                        0x53AC => pos = Some(uint(v)),
                        _ => {}
                    }
                }
                let Some(pos) = pos.and_then(|p| p.checked_add(base)).filter(|p| *p < end) else { continue };
                if id == SEEKHEAD {
                    if !heads.contains(&pos) {
                        heads.push(pos);
                    }
                } else if !m.at.contains(&(id, pos)) {
                    m.at.push((id, pos));
                }
            }
        }
        if let Some(b) = m.top(INFO, 1 << 20) {
            for (k, v) in elems(&b) {
                if k == 0x2AD7B1 && uint(v) > 0 {
                    m.scale = uint(v) as f64 / 1e9;
                }
            }
        }
        if let Some(b) = m.top(TRACKS, 64 << 20) {
            m.tracks = elems(&b).into_iter().filter(|e| e.0 == 0xAE).filter_map(|e| mkv_track(e.1)).collect();
        }
        Some(m)
    }

    /// A top element's body (the first of its kind that can be read).
    fn top(&mut self, id: u32, most: u64) -> Option<Vec<u8>> {
        for at in self.at.iter().filter(|a| a.0 == id).map(|a| a.1).collect::<Vec<_>>() {
            if let Some((i, b, s)) = self.r.head(at) {
                if i == id {
                    if let Some(v) = self.r.body(b, s, most) {
                        return Some(v);
                    }
                }
            }
        }
        None
    }

    fn inside(&mut self) -> Inside {
        let tracks = self.tracks.iter().map(|t| t.t.clone()).collect();
        let chapters = self.top(CHAPTERS, 16 << 20).map(|b| mkv_chapters(&b)).unwrap_or_default();
        Inside { tracks, chapters }
    }

    /// How many blocks the track has by its statistics tag (mkvmerge writes it).
    fn told(&mut self, uid: u64) -> Option<u64> {
        let b = self.top(TAGS, 16 << 20)?;
        for (_, tag) in elems(&b).into_iter().filter(|e| e.0 == 0x7373) {
            let es = elems(tag);
            let mine = es.iter().filter(|e| e.0 == 0x63C0).any(|t| elems(t.1).iter().any(|u| u.0 == 0x63C5 && uint(u.1) == uid));
            if !mine {
                continue;
            }
            for (_, s) in es.iter().filter(|e| e.0 == 0x67C8) {
                let f = elems(s);
                let is = f.iter().any(|x| x.0 == 0x45A3 && text(x.1).starts_with("NUMBER_OF_FRAMES"));
                if let Some(n) = is.then(|| f.iter().find(|x| x.0 == 0x4487).and_then(|x| text(x.1).parse().ok())).flatten() {
                    return Some(n);
                }
            }
        }
        None
    }

    fn read(&mut self, id: u64, near: f64, cancel: &AtomicBool, part: &mut dyn FnMut(&[Cue]) -> bool) -> Option<Vec<Cue>> {
        let k = self.tracks.iter().position(|t| t.t.id == id)?;
        let uid = self.tracks[k].uid;
        let told = self.told(uid);
        // the index: (time, cluster, place in the cluster) of this track's blocks, and every cluster it names
        let mut mine: Vec<(u64, Option<u64>)> = Vec::new();
        let mut clusters: Vec<(f64, u64)> = Vec::new();
        if let Some(b) = self.top(CUES, 256 << 20) {
            for (_, p) in elems(&b).into_iter().filter(|e| e.0 == 0xBB) {
                let es = elems(p);
                let t = es.iter().find(|e| e.0 == 0xB3).map(|e| uint(e.1)).unwrap_or(0) as f64 * self.scale;
                for (_, tp) in es.iter().filter(|e| e.0 == 0xB7) {
                    let (mut tr, mut cl, mut rel) = (0, None, None);
                    for (i, v) in elems(tp) {
                        match i {
                            0xF7 => tr = uint(v),
                            0xF1 => cl = uint(v).checked_add(self.base),
                            0xF0 => rel = Some(uint(v)),
                            _ => {}
                        }
                    }
                    let Some(cl) = cl else { continue };
                    clusters.push((t, cl));
                    if tr == id {
                        mine.push((cl, rel));
                    }
                }
            }
        }
        let mut raw: Vec<(Raw, bool)> = Vec::new();
        if !mine.is_empty() {
            mine.sort_unstable();
            mine.dedup();
            let mut last = (u64::MAX, 0.0, 0, 0);
            let mut done = HashSet::new();
            let mut whole = HashSet::new();
            for (cl, rel) in mine {
                if cancel.load(Ordering::Relaxed) {
                    return None;
                }
                if last.0 != cl {
                    let Some((CLUSTER, b, s)) = self.r.head(cl) else { continue };
                    let Some(t) = self.cluster_time(b) else { continue };
                    last = (cl, t, b, s.map(|s| b + s).unwrap_or(self.end).min(self.end));
                }
                let (_, t, b, end) = last;
                let Some(rel) = rel else {
                    if whole.insert(cl) {
                        self.walk(k, b, end, t, cancel, &mut raw);
                    }
                    continue;
                };
                // (one index entry stands for all blocks of the same moment: read on while they are this track's)
                let mut at = b + rel;
                while at < end && done.insert(at) {
                    let Some((i, bb, Some(s))) = self.r.head(at) else { break };
                    if !self.block(k, i, bb, s, t, &mut raw) {
                        break;
                    }
                    at = bb + s;
                }
            }
            if told.is_none_or(|n| raw.len() as u64 >= n) && !raw.is_empty() {
                return Some(self.finish(k, raw));
            }
            raw.clear();
        }
        if told == Some(0) {
            return Some(Vec::new());
        }
        // no index of its lines: every cluster in turn, from the one being watched
        clusters.sort_by(|a, b| a.0.total_cmp(&b.0));
        let first = self.first_cluster?;
        let from = clusters.iter().rev().find(|c| c.0 <= near).map(|c| c.1).filter(|c| *c > first).unwrap_or(first);
        self.r.win = 4096;
        let mut told_at = std::time::Instant::now();
        let mut given = 0;
        for (start, stop) in [(from, self.end), (first, from)] {
            let mut at = start;
            while at < stop {
                if cancel.load(Ordering::Relaxed) {
                    return None;
                }
                let Some((i, b, s)) = self.r.head(at) else { break };
                let next = if i == CLUSTER {
                    let t = self.cluster_time(b).unwrap_or(0.0);
                    let end = s.map(|s| b + s).unwrap_or(self.end).min(self.end);
                    self.walk(k, b, end, t, cancel, &mut raw)
                } else {
                    let Some(s) = s else { break };
                    b + s
                };
                if next <= at {
                    break;
                }
                at = next;
                if raw.len() > given && told_at.elapsed().as_millis() > 400 {
                    given = raw.len();
                    let v = self.finish(k, raw.clone());
                    if !part(&v) {
                        return None;
                    }
                    told_at = std::time::Instant::now();
                }
            }
        }
        Some(self.finish(k, raw))
    }

    fn cluster_time(&mut self, body: u64) -> Option<f64> {
        let mut at = body;
        for _ in 0..8 {
            let (id, b, s) = self.r.head(at)?;
            let s = s?;
            if id == 0xE7 {
                return Some(uint(self.r.get(b, s.min(8) as usize)?) as f64 * self.scale);
            }
            at = b + s;
        }
        None
    }

    /// The track's blocks in one cluster; where the next cluster starts.
    fn walk(&mut self, k: usize, from: u64, end: u64, t: f64, cancel: &AtomicBool, raw: &mut Vec<(Raw, bool)>) -> u64 {
        let mut at = from;
        while at < end {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            let Some((i, b, s)) = self.r.head(at) else { return end };
            // (a cluster that doesn't say its size ends where the next top element starts)
            if matches!(i, CLUSTER | CUES | TAGS | CHAPTERS | SEEKHEAD | TRACKS | INFO) || i == 0x1941A469 {
                return at;
            }
            let Some(s) = s else { return end };
            self.block(k, i, b, s, t, raw);
            at = b + s;
        }
        at
    }

    /// A block group or simple block: read if it is this track's (true).
    fn block(&mut self, k: usize, id: u32, body: u64, size: u64, t: f64, raw: &mut Vec<(Raw, bool)>) -> bool {
        let num = self.tracks[k].t.id;
        let (mut at, mut len, mut lasts) = (body, size, self.tracks[k].lasts);
        match id {
            0xA3 => {}
            0xA0 => {
                let mut found = None;
                let mut i = body;
                while i < body + size {
                    let Some((e, b, Some(s))) = self.r.head(i) else { break };
                    match e {
                        0xA1 => {
                            // (another track's: the rest of the group doesn't matter)
                            let Some(h) = self.r.get(b, s.min(8) as usize) else { return false };
                            if vint(h, false).map(|v| v.0) != Some(num) {
                                return false;
                            }
                            found = Some((b, s));
                        }
                        0x9B => lasts = self.r.get(b, s.min(8) as usize).map(|v| uint(v) as f64 * self.scale),
                        _ => {}
                    }
                    i = b + s;
                }
                let Some((b, s)) = found else { return false };
                (at, len) = (b, s);
            }
            _ => return false,
        }
        let Some(h) = self.r.get(at, len.min(12) as usize) else { return false };
        let Some((n, a)) = vint(h, false).filter(|v| v.0 == num) else { return false };
        let Some(rel) = h.get(a..a + 2).map(|b| i16::from_be_bytes([b[0], b[1]])) else { return false };
        debug_assert_eq!(n, num);
        let head = a as u64 + 3;
        // (a block without words keeps its place in the count too: with one drawing left out of it the index was taken for
        // a wrong one, and the whole film was read: second code review, C4)
        let empty = |raw: &mut Vec<(Raw, bool)>| raw.push(((t + rel as f64 * self.scale, f64::NAN, String::new()), false));
        if len <= head || len > 1 << 20 {
            empty(raw);
            return true;
        }
        let Some(data) = self.r.get(at + head, (len - head) as usize).map(|d| d.to_vec()) else { return true };
        let tr = &self.tracks[k];
        let data = if tr.zlib {
            match miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&data, 256 << 10) {
                Ok(d) => d,
                Err(_) => {
                    empty(raw);
                    return true;
                }
            }
        } else if tr.front.is_empty() {
            data
        } else {
            [tr.front.as_slice(), &data].concat()
        };
        let from = t + rel as f64 * self.scale;
        let to = lasts.map(|d| from + d).unwrap_or(f64::NAN);
        let s = String::from_utf8_lossy(&data);
        let s = s.trim_end_matches('\0');
        let (words, placed) = match tr.words {
            // ReadOrder, Layer, Style, Name, MarginL, MarginR, MarginV, Effect, Text
            Words::Ass => match s.splitn(9, ',').nth(8).and_then(ass_text) {
                Some(w) => w,
                None => {
                    empty(raw);
                    return true;
                }
            },
            _ => (s.to_string(), false),
        };
        // (a line of more than 16 KB is no subtitle: a small file made of them took gigabytes: second code review, C7)
        // (an empty line keeps its place in the count: `told`)
        raw.push(((from, to, if is_blank(&words) || words.len() > 16 << 10 { String::new() } else { words }), placed));
        true
    }

    fn finish(&self, k: usize, mut raw: Vec<(Raw, bool)>) -> Vec<Cue> {
        raw.retain(|r| !r.0.2.is_empty());
        raw.sort_by(|a, b| a.0.0.total_cmp(&b.0.0));
        let raw = if self.tracks[k].words == Words::Ass { ass_tidy(raw) } else { raw.into_iter().map(|r| r.0).collect() };
        to_cues(&raw)
    }
}

fn mkv_track(b: &[u8]) -> Option<MkvTrack> {
    let (mut num, mut uid, mut kind, mut codec, mut name) = (0, 0, 0, String::new(), String::new());
    let (mut lang, mut bcp) = ("eng".to_string(), None);
    let (mut default, mut forced, mut on, mut lasts) = (true, false, true, None);
    let (mut zlib, mut front) = (false, Vec::new());
    for (id, v) in elems(b) {
        match id {
            0xD7 => num = uint(v),
            0x73C5 => uid = uint(v),
            0x83 => kind = uint(v),
            0x86 => codec = text(v),
            0x536E => name = text(v),
            0x22B59C => lang = text(v),
            0x22B59D => bcp = Some(text(v)),
            0x88 => default = uint(v) != 0,
            0x55AA => forced = uint(v) != 0,
            0xB9 => on = uint(v) != 0,
            0x23E383 => lasts = Some(uint(v) as f64 / 1e9),
            0x6D80 => {
                for (_, e) in elems(v).into_iter().filter(|e| e.0 == 0x6240) {
                    let es = elems(e);
                    // (an encrypted track can't be read)
                    if es.iter().any(|x| x.0 == 0x5033 && uint(x.1) == 1) {
                        return None;
                    }
                    let scope = es.iter().find(|x| x.0 == 0x5032).map(|x| uint(x.1)).unwrap_or(1);
                    if scope & 1 == 0 {
                        continue;
                    }
                    for (_, c) in es.iter().filter(|x| x.0 == 0x5034) {
                        let cs = elems(c);
                        match cs.iter().find(|x| x.0 == 0x4254).map(|x| uint(x.1)).unwrap_or(0) {
                            0 => zlib = true,
                            3 => front = cs.iter().find(|x| x.0 == 0x4255).map(|x| x.1.to_vec()).unwrap_or_default(),
                            _ => return None,
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let words = match codec.as_str() {
        "S_TEXT/UTF8" | "S_TEXT/ASCII" => Words::Plain,
        "S_TEXT/WEBVTT" => Words::Vtt,
        "S_TEXT/ASS" | "S_TEXT/SSA" | "S_ASS" | "S_SSA" => Words::Ass,
        _ => return None,
    };
    if kind != 0x11 || num == 0 || !on {
        return None;
    }
    let lang = lang2(bcp.as_deref().unwrap_or(&lang));
    let forced = forced || name.to_lowercase().contains("forced");
    Some(MkvTrack { t: TextTrack { id: num, lang, name, default, forced }, uid, words, zlib, front, lasts })
}

fn mkv_chapters(b: &[u8]) -> Vec<Chapter> {
    let flag = |e: &[(u32, &[u8])], id: u32, no: bool| e.iter().find(|x| x.0 == id).map(|x| uint(x.1) != 0).unwrap_or(no);
    let editions: Vec<Vec<(u32, &[u8])>> = elems(b).into_iter().filter(|e| e.0 == 0x45B9).map(|e| elems(e.1)).filter(|e| !flag(e, 0x45BD, false)).collect();
    let Some(ed) = editions.iter().find(|e| flag(e, 0x45DB, false)).or(editions.first()) else { return Vec::new() };
    let mut out = Vec::new();
    for (_, a) in ed.iter().filter(|e| e.0 == 0xB6) {
        let a = elems(a);
        if flag(&a, 0x98, false) || !flag(&a, 0x4598, true) {
            continue;
        }
        let Some(at) = a.iter().find(|x| x.0 == 0x91).map(|x| uint(x.1) as f64 / 1e9) else { continue };
        let names = a
            .iter()
            .filter(|x| x.0 == 0x80)
            .filter_map(|d| {
                let d = elems(d.1);
                let n = d.iter().find(|x| x.0 == 0x85).map(|x| text(x.1)).filter(|n| !n.is_empty())?;
                let l = d.iter().find(|x| x.0 == 0x437D).or(d.iter().find(|x| x.0 == 0x437C)).map(|x| text(x.1)).unwrap_or("eng".into());
                Some((lang2(&l), n))
            })
            .collect();
        out.push(Chapter { at, names });
    }
    out
}

// ---------------------------------------------------------------------- MP4

/// A QuickTime / tx3g text sample: a length, the words, then boxes (their style).
fn tx3g(b: &[u8]) -> String {
    if b.len() < 2 {
        return String::new();
    }
    let n = (be16(b, 0) as usize).min(b.len() - 2);
    let t = &b[2..2 + n];
    let s = match t {
        [0xFE, 0xFF, r @ ..] => String::from_utf16_lossy(&r.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        [0xFF, 0xFE, r @ ..] => String::from_utf16_lossy(&r.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()),
        _ => String::from_utf8_lossy(t).to_string(),
    };
    // italics (songs, voices from off): the parts the style box marks, unless that is the whole line's usual look
    let Some(st) = child(&b[2 + n..], b"styl") else { return s };
    let chars: Vec<char> = s.chars().collect();
    let mut marks = vec![false; chars.len()];
    for k in 0..be16(st, 0) as usize {
        let i = 2 + k * 12;
        if i + 12 > st.len() {
            break;
        }
        if st[i + 6] & 2 != 0 {
            let (a, z) = (be16(st, i) as usize, (be16(st, i + 2) as usize).min(chars.len()));
            marks[a.min(z)..z].fill(true);
        }
    }
    let mut out = String::new();
    let mut on = false;
    for (c, m) in chars.iter().zip(&marks) {
        if *m != on {
            out.push_str(if *m { "<i>" } else { "</i>" });
            on = *m;
        }
        out.push(*c);
    }
    if on {
        out.push_str("</i>");
    }
    out
}

/// A WebVTT sample: cue boxes with their text.
fn wvtt(b: &[u8]) -> String {
    let v: Vec<String> = boxes(b).into_iter().filter(|x| &x.0 == b"vttc").filter_map(|x| child(x.1, b"payl").map(|p| String::from_utf8_lossy(p).to_string())).collect();
    v.join("\n")
}

fn is_text(t: &mp4::Track) -> bool {
    matches!(&t.kind, b"sbtl" | b"text" | b"subt" | b"clcp") && matches!(&t.codec, b"tx3g" | b"text" | b"wvtt") && !t.samples.is_empty()
}

/// mdhd's packed language: three letters of five bits (an old QuickTime number says nothing we use).
fn lang_of(l: u16) -> String {
    if l < 0x400 || l == 0x7FFF {
        return String::new();
    }
    lang2(&[l >> 10 & 31, l >> 5 & 31, l & 31].iter().map(|c| (*c as u8 + 0x60) as char).collect::<String>())
}

fn mp4_look(p: &Path) -> Option<Inside> {
    let m = mp4::open(p).ok()?;
    let chap: Vec<u32> = m.tracks.iter().flat_map(|t| t.chap.iter().copied()).collect();
    let texts: Vec<&mp4::Track> = m.tracks.iter().filter(|t| is_text(t) && !chap.contains(&t.id)).collect();
    // (no name says "forced" here: a track with a handful of lines beside a full one is for foreign parts only)
    let lines = |t: &mp4::Track| t.samples.iter().filter(|s| s.size > 2).count();
    let most = texts.iter().map(|t| lines(t)).max().unwrap_or(0);
    // (an empty handler name, and the ones tools write by themselves, say nothing)
    let named = |t: &mp4::Track| {
        let h = &t.handler_name;
        let h = match h.first() {
            Some(n) if *n as usize == h.len() - 1 => &h[1..],
            _ => h,
        };
        let n = text(h);
        let l = n.to_lowercase();
        if ["handler", "apple", "gpac", "l-smash", "core media", "bento"].iter().any(|w| l.contains(w)) || l == "subtitle" || l == "subtitles" { String::new() } else { n }
    };
    let tracks = texts
        .iter()
        .map(|t| {
            let name = named(t);
            // tx3g's display flags: every sample / some samples forced
            let flags = t.entries.first().filter(|_| &t.codec == b"tx3g").map(|e| be32(e, 16)).unwrap_or(0);
            let forced = flags & 0x8000_0000 != 0 || name.to_lowercase().contains("forced") || lines(t) * 8 < most;
            TextTrack { id: t.id as u64, lang: lang_of(t.lang), forced, name, default: t.tk_flags & 1 != 0 && texts.len() > 1 }
        })
        .collect();
    let mut chapters = Vec::new();
    if let Some(t) = m.tracks.iter().find(|t| chap.contains(&t.id) && matches!(&t.kind, b"text" | b"sbtl") && !t.samples.is_empty()) {
        let mut f = File::open(p).ok()?;
        for (i, s) in t.samples.iter().enumerate().take(5000).filter(|s| s.1.size < 1 << 16) {
            let name = mp4::read_sample(&mut f, s).map(|b| tx3g(&b)).unwrap_or_default();
            chapters.push(Chapter { at: t.pts(i).max(0.0), names: named_one(&name) });
        }
    }
    if chapters.is_empty() {
        // Nero's list: version, flags, a reserved byte in version 1... then the count, each: 100 ns, length, name
        for e in m.extras.iter().filter(|e| e.len() > 8 && &e[4..8] == b"udta") {
            let Some(c) = child(&e[8..], b"chpl") else { continue };
            let mut i = if c.first() == Some(&1) { 8 } else { 4 };
            let n = c.get(i).copied().unwrap_or(0);
            i += 1;
            for _ in 0..n {
                let Some(len) = c.get(i + 8).map(|l| *l as usize) else { break };
                let Some(t) = c.get(i + 9..i + 9 + len) else { break };
                chapters.push(Chapter { at: be64(c, i) as f64 / 1e7, names: named_one(&text(t)) });
                i += 9 + len;
            }
        }
    }
    Some(Inside { tracks, chapters })
}

fn named_one(n: &str) -> Vec<(String, String)> {
    let n = n.trim();
    if n.is_empty() { Vec::new() } else { vec![(String::new(), n.to_string())] }
}

fn mp4_read(p: &Path, id: u64, cancel: &AtomicBool) -> Option<Vec<Cue>> {
    let m = mp4::open(p).ok()?;
    let t = m.tracks.iter().find(|t| t.id as u64 == id && is_text(t))?;
    let mut f = File::open(p).ok()?;
    let mut raw: Vec<Raw> = Vec::new();
    for (i, s) in t.samples.iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        if s.size <= 2 || s.size > 1 << 20 {
            continue; // a gap between two lines
        }
        let Ok(b) = mp4::read_sample(&mut f, s) else { continue };
        let words = if &t.codec == b"wvtt" { wvtt(&b) } else { tx3g(&b) };
        if is_blank(&words) {
            continue;
        }
        let from = t.pts(i);
        let to = from + s.dur as f64 / t.timescale.max(1) as f64;
        if to <= 0.0 {
            continue; // before the video's own start
        }
        // the same line in two samples after each other is one line
        if let Some(l) = raw.last_mut().filter(|l| l.2 == words && (l.1 - from).abs() < 0.02) {
            l.1 = to;
            continue;
        }
        raw.push((from.max(0.0), to, words));
    }
    Some(to_cues(&raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn el(id: u32, body: &[u8]) -> Vec<u8> {
        let b = id.to_be_bytes();
        let skip = b.iter().position(|x| *x != 0).unwrap();
        let mut v = b[skip..].to_vec();
        v.extend((body.len() as u64 | 1 << 56).to_be_bytes());
        v.extend(body);
        v
    }
    fn num(id: u32, n: u64) -> Vec<u8> {
        el(id, &n.to_be_bytes())
    }
    fn cat(v: &[Vec<u8>]) -> Vec<u8> {
        v.concat()
    }
    fn block(track: u8, rel: i16, dur: Option<u64>, data: &[u8]) -> Vec<u8> {
        let mut b = vec![0x80 | track];
        b.extend(rel.to_be_bytes());
        b.push(0);
        b.extend(data);
        let mut g = el(0xA1, &b);
        if let Some(d) = dur {
            g.extend(num(0x9B, d));
        }
        el(0xA0, &g)
    }
    fn track(n: u64, codec: &str, more: &[Vec<u8>]) -> Vec<u8> {
        el(0xAE, &cat(&[num(0xD7, n), num(0x73C5, n), num(0x83, 0x11), el(0x86, codec.as_bytes()), cat(more)]))
    }
    fn file(name: &str, tracks: &[Vec<u8>], rest: &[Vec<u8>]) -> std::path::PathBuf {
        let seg = cat(&[el(INFO, &num(0x2AD7B1, 1_000_000)), el(TRACKS, &cat(tracks)), cat(rest)]);
        let p = std::env::temp_dir().join(format!("fv-inside-{}-{name}.mkv", std::process::id()));
        std::fs::write(&p, cat(&[el(0x1A45DFA3, &[]), el(SEGMENT, &seg)])).unwrap();
        p
    }
    fn read(p: &Path, id: u64) -> Vec<Cue> {
        let v = read_track(p, id, 0.0, &AtomicBool::new(false), &mut |_| true).unwrap();
        let _ = std::fs::remove_file(p);
        v
    }

    #[test]
    fn packed_blocks() {
        let z = miniz_oxide::deflate::compress_to_vec_zlib("Hello, <i>you</i>".as_bytes(), 6);
        let zip = el(0x6D80, &el(0x6240, &el(0x5034, &num(0x4254, 0))));
        let cut = el(0x6D80, &el(0x6240, &el(0x5034, &cat(&[num(0x4254, 3), el(0x4255, b"Wel")]))));
        let c = el(CLUSTER, &cat(&[num(0xE7, 5000), block(1, 100, Some(1500), &z), block(2, -200, Some(1000), b"come")]));
        let p = file("packed", &[track(1, "S_TEXT/UTF8", &[zip]), track(2, "S_TEXT/UTF8", &[cut, el(0x22B59C, b"rus")])], &[c]);
        let i = look(&p);
        assert_eq!(i.tracks.iter().map(|t| t.lang.as_str()).collect::<Vec<_>>(), ["en", "ru"]);
        let b = read_track(&p, 2, 0.0, &AtomicBool::new(false), &mut |_| true).unwrap();
        assert_eq!((b[0].from, b[0].text.as_str()), (4.8, "Welcome"));
        let a = read(&p, 1);
        assert_eq!((a[0].from, a[0].to, a[0].text.as_str(), a[0].styles.len()), (5.1, 6.6, "Hello, you", 1));
    }

    #[test]
    fn ass_as_plain_text() {
        let c = |rel, t: &str| block(1, rel, Some(1000), format!("1,0,Default,,0,0,0,,{t}").as_bytes());
        let cl = el(CLUSTER, &cat(&[num(0xE7, 0), c(0, "{\\an8\\fs20}One,{\\i1} two{\\i0}\\Nthree"), c(2000, "{\\p1}m 0 0 l 10 10{\\p0}"), c(3000, "{\\pos(10,20)}SHOP"), c(4000, "Four"), c(4000, "Four"), c(6000, "Five{a note}")]));
        let v = read(&file("ass", &[track(1, "S_TEXT/ASS", &[])], &[cl]), 1);
        assert_eq!(v.iter().map(|c| c.text.as_str()).collect::<Vec<_>>(), ["One, two\nthree", "Four", "Five"]);
        assert!(v[0].top && !v[1].top && v[0].styles[0].italic);
    }

    #[test]
    fn best_track() {
        let t = |id, lang: &str, name: &str, default, forced| TextTrack { id, lang: lang.into(), name: name.into(), default, forced };
        let v = [t(1, "en", "Forced", true, true), t(2, "en", "SDH", false, false), t(3, "en", "", false, false), t(4, "ru", "", false, false), t(5, "de", "", true, false)];
        assert_eq!(best(&v, &["ru", "en"]).unwrap().id, 4);
        assert_eq!(best(&v, &["en"]).unwrap().id, 3);
        assert_eq!(best(&v, &["nl"]).unwrap().id, 5);
        assert_eq!(best(&v[..4], &["nl"]).unwrap().id, 3);
        assert!(best(&v[..1], &["en"]).is_none());
        assert_eq!((lang2("eng"), lang2("pt-BR"), lang2("und")), ("en".into(), "pt".into(), "".into()));
    }

    /// Damaged files end, whatever they say.
    #[test]
    fn broken_files() {
        let c = el(CLUSTER, &cat(&[num(0xE7, 5000), block(1, 100, Some(1500), b"Hello")]));
        let p = file("broken", &[track(1, "S_TEXT/UTF8", &[])], &[el(CHAPTERS, &el(0x45B9, &el(0xB6, &num(0x91, 7)))), c]);
        let good = std::fs::read(&p).unwrap();
        let mut seed = 7u32;
        for k in 0..900 {
            let mut b = good.clone();
            for _ in 0..1 + k % 5 {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let i = (seed >> 8) as usize % b.len();
                b[i] = (seed >> 3) as u8;
            }
            if k % 3 == 0 {
                b.truncate((seed >> 9) as usize % good.len());
            }
            std::fs::write(&p, &b).unwrap();
            look(&p);
            read_track(&p, 1, 0.0, &AtomicBool::new(false), &mut |_| true);
        }
        let _ = std::fs::remove_file(&p);
    }
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
#[cfg(test)]
mod proof_s4 {
    use super::*;

    fn el(id: u32, body: &[u8]) -> Vec<u8> {
        let b = id.to_be_bytes();
        let skip = b.iter().position(|x| *x != 0).unwrap();
        let mut v = b[skip..].to_vec();
        v.extend((body.len() as u64 | 1 << 56).to_be_bytes());
        v.extend(body);
        v
    }
    fn num(id: u32, n: u64) -> Vec<u8> {
        el(id, &n.to_be_bytes())
    }
    fn place(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join("fv-review2");
        std::fs::create_dir_all(&d).unwrap();
        d.join(format!("s4-{}-{name}.mkv", std::process::id()))
    }
    fn ass_line(rel: i16, t: &str) -> Vec<u8> {
        let mut b = vec![0x81];
        b.extend(rel.to_be_bytes());
        b.push(0);
        b.extend(format!("1,0,Default,,0,0,0,,{t}").as_bytes());
        el(0xA0, &[el(0xA1, &b), num(0x9B, 1000)].concat())
    }
    /// An .mkv as mkvmerge makes it: every line in the index, and its statistics tag tells how many blocks there are.
    /// True: reading the track left the index and walked the whole file (Mkv::read sets the small window only then).
    fn walked(name: &str, lines: &[Vec<u8>]) -> (bool, usize) {
        let info = el(INFO, &num(0x2AD7B1, 1_000_000));
        let tracks = el(TRACKS, &el(0xAE, &[num(0xD7, 1), num(0x73C5, 1), num(0x83, 0x11), el(0x86, b"S_TEXT/ASS")].concat()));
        let told = lines.len().to_string();
        let tags = el(TAGS, &el(0x7373, &[el(0x63C0, &num(0x63C5, 1)), el(0x67C8, &[el(0x45A3, b"NUMBER_OF_FRAMES"), el(0x4487, told.as_bytes())].concat())].concat()));
        let time = num(0xE7, 0);
        let cues = |cluster: u64| {
            let mut rel = time.len() as u64;
            let mut v = Vec::new();
            for l in lines {
                v.extend(el(0xBB, &[num(0xB3, 0), el(0xB7, &[num(0xF7, 1), num(0xF1, cluster), num(0xF0, rel)].concat())].concat()));
                rel += l.len() as u64;
            }
            el(CUES, &v)
        };
        // (all numbers are 8 bytes, so the index is as long whatever it says)
        let at = (info.len() + tracks.len() + tags.len() + cues(0).len()) as u64;
        let cluster = el(CLUSTER, &[time.clone(), lines.concat()].concat());
        let p = place(name);
        std::fs::write(&p, [el(0x1A45DFA3, &[]), el(SEGMENT, &[info, tracks, tags, cues(at), cluster].concat())].concat()).unwrap();
        let mut m = Mkv::open(&p).unwrap();
        let v = m.read(1, 0.0, &AtomicBool::new(false), &mut |_| true).unwrap();
        let r = (m.r.win != 32 * 1024, v.len());
        drop(m);
        let _ = std::fs::remove_file(&p);
        r
    }

    #[test]
    fn control_the_index_is_used() {
        assert_eq!(walked("plain", &[ass_line(0, "One"), ass_line(2000, "Two"), ass_line(4000, "Three")]), (false, 3));
    }
    /// NEW-1: one drawing among the lines (every typeset anime release): `block` leaves it out of the count, so the
    /// count never reaches the tag's, the good index is thrown away and the whole film is walked.
    #[test]
    fn new1_a_drawing_does_not_cost_the_index() {
        assert_eq!(walked("drawing", &[ass_line(0, "One"), ass_line(2000, "{\\p1}m 0 0 l 10 10{\\p0}"), ass_line(4000, "Three")]), (false, 2));
    }

    /// D7: how long `read_track` takes on a file without an index (english_inside calls it on the window's thread).
    /// Writes 300 MB in %TEMP% and removes it. 60,000 blocks; a 2 hour film has about 700,000, so times 12, and this
    /// file is still in Windows' cache: the best case.
    #[test]
    #[ignore = "a measurement: why English from inside the video is read on a thread (D7)"]
    fn d7_a_walk_is_too_long_for_the_window() {
        use std::io::Write;
        let p = place("walk");
        {
            let mut f = std::io::BufWriter::new(std::fs::File::create(&p).unwrap());
            f.write_all(&el(0x1A45DFA3, &[])).unwrap();
            f.write_all(&[0x18, 0x53, 0x80, 0x67, 0x01, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]).unwrap(); // no size said
            f.write_all(&el(INFO, &num(0x2AD7B1, 1_000_000))).unwrap();
            f.write_all(&el(TRACKS, &el(0xAE, &[num(0xD7, 1), num(0x73C5, 1), num(0x83, 0x11), el(0x86, b"S_TEXT/ASS")].concat()))).unwrap();
            let mut other = vec![0u8; 5000];
            other[0] = 0x82; // track 2, a picture
            let other = el(0xA3, &other);
            for k in 0..300u64 {
                let mut c = num(0xE7, k * 1000);
                for _ in 0..200 {
                    c.extend(&other);
                }
                c.extend(ass_line(0, "A line"));
                f.write_all(&el(CLUSTER, &c)).unwrap();
            }
            f.flush().unwrap();
        }
        let t = std::time::Instant::now();
        let v = read_track(&p, 1, 0.0, &AtomicBool::new(false), &mut |_| true);
        let took = t.elapsed();
        let _ = std::fs::remove_file(&p);
        assert_eq!(v.map(|v| v.len()), Some(300));
        assert!(took.as_millis() < 100, "{took:?} for 60,000 blocks: about {:?} for a film of 2 hours, from memory", took * 12);
    }
}

