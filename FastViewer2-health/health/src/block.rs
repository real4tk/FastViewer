// One block of the health log: a day, a month of older days summed up, or everything before that. The same type
// holds what the writer has not written yet (a delta), so writing = read the file, add the deltas, write it back.
//
// Text form (one block; every line is "name key=value key=value ...", and a `path=` pair is always last and takes the
// rest of the line, so folder names with spaces need no quoting):
//   [2026-12-05] 2.0.0-beta.1
//   opens photo=500 video=290 song=22
//   switch n=799 slow=3 typical=1.1 p90=9.8 slowest=312 hist=5:12,9:300
//   folder n=210 slow=3 worst=312 watched=1200 files=803 drive=ssd path=D:\Clips
// `typical` and `p90` are written for people reading the file; the histogram is what is read back.
use std::collections::{BTreeMap, BTreeSet};

use crate::date::Date;
use crate::hist::Hist;

/// What a block covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Span {
    /// Everything before the first month still kept (the date is that month's first day).
    Before(Date),
    /// A month (y, m) of days older than the days kept one by one.
    Month(i32, u8),
    Day(Date),
}

impl Span {
    /// Sort key: older first.
    pub fn key(&self) -> (i64, u8) {
        match *self {
            Span::Before(d) => (d.days(), 0),
            Span::Month(y, m) => (Date::new(y, m, 1).days(), 1),
            Span::Day(d) => (d.days(), 2),
        }
    }
    pub fn first_day(&self) -> Date {
        match *self {
            Span::Before(d) | Span::Day(d) => d,
            Span::Month(y, m) => Date::new(y, m, 1),
        }
    }
}

/// A timing: its histogram plus the exact slowest value.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Timing {
    pub hist: Hist,
    pub max: f64,
}

impl Timing {
    pub fn add(&mut self, ms: f64) {
        self.hist.add(ms);
        if ms > self.max {
            self.max = ms;
        }
    }
    pub fn n(&self) -> u64 {
        self.hist.n()
    }
    pub fn merge(&mut self, o: &Timing) {
        self.hist.merge(&o.hist);
        self.max = self.max.max(o.max);
    }
    pub fn typical(&self) -> f64 {
        self.hist.percentile(0.5).min(self.max)
    }
    pub fn p90(&self) -> f64 {
        self.hist.percentile(0.9).min(self.max)
    }
    /// How many took longer than `ms` (counted from the histogram: buckets wholly above `ms`).
    pub fn over(&self, ms: f64) -> u64 {
        self.hist.over(ms)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Folder {
    pub path: String,
    /// Switches shown in this folder, how many were slow, the slowest.
    pub n: u64,
    pub slow: u64,
    pub worst: f64,
    /// Seconds of video and music watched in it (fun stats: most-watched folder).
    pub watched: f64,
    /// How many files it held (the largest seen), and its drive kind (sys::drive_kind).
    pub files: u64,
    pub drive: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stutter {
    pub path: String,
    pub dropped: u64,
    pub shown: u64,
    /// The longest time the picture stood still while it should have moved, ms.
    pub stall: f64,
    pub fps: f64,
    pub drive: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Videos {
    /// Videos and songs played (for at least a second), and how many stuttered.
    pub n: u64,
    pub stuttered: u64,
    /// Seconds on the clock while playing, and seconds of the media played (more than the clock at 2x).
    pub watched: f64,
    pub media: f64,
    /// Pictures shown and dropped (videos only).
    pub shown: u64,
    pub dropped: u64,
    /// The music part of `watched` (songs).
    pub music: f64,
}

/// Longest run of days in a row with FastViewer used, kept in the Before block (its days are gone one by one).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Streak {
    pub len: u32,
    pub from: Date,
    pub to: Date,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    pub span: Span,
    pub versions: Vec<String>,
    pub photos: u64,
    pub videos: u64,
    pub songs: u64,
    pub switch: Timing,
    pub slow: u64,
    /// Switches of 100 ms or more (counted exactly, like `slow`).
    pub over_blink: u64,
    pub open: Timing,
    pub cold_photo: Timing,
    pub cold_video: Timing,
    pub video: Videos,
    pub mem_peak: f64,
    pub idle_sum: f64,
    pub idle_n: u64,
    pub idle_max: f64,
    pub decode: BTreeMap<String, u64>,
    pub sound_stopped: u64,
    pub flash: u64,
    pub errors: u64,
    pub saved: BTreeMap<String, u64>,
    /// Bytes before and after "Smaller file" (space saved = in - out).
    pub smaller_in: u64,
    pub smaller_out: u64,
    pub counts: BTreeMap<String, u64>,
    /// Files opened per hour of the day.
    pub hours: [u64; 24],
    /// Months: the days of the month FastViewer was used. Before: only their number in `days_n`.
    pub days: BTreeSet<u8>,
    pub days_n: u64,
    /// Months and Before: the day with the most files opened.
    pub busiest: Option<(Date, u64)>,
    /// Before only: the longest streak inside it, and the streak still running at its end (len, last day).
    pub longest: Streak,
    pub tail: Streak,
    pub folders: Vec<Folder>,
    pub stutters: Vec<Stutter>,
    pub clips: Vec<(String, f64)>,
    /// Lines a newer FastViewer wrote that this one doesn't know: kept as they are.
    pub extra: Vec<String>,
}

/// A switch slower than this is "slow" (the user notices 0.1 s; 50 ms is three pictures at 60 Hz).
pub const SLOW_MS: f64 = 50.0;
/// "Faster than a blink" (fun stats): a blink takes 100-400 ms.
pub const BLINK_MS: f64 = 100.0;

/// How many folders / stutters / clips a block keeps (a day, a month, Before).
pub fn caps(span: &Span) -> (usize, usize, usize) {
    match span {
        Span::Day(_) => (10, 5, 5),
        Span::Month(..) => (12, 5, 10),
        Span::Before(_) => (20, 5, 20),
    }
}

impl Block {
    pub fn new(span: Span) -> Block {
        Block {
            span,
            versions: Vec::new(),
            photos: 0,
            videos: 0,
            songs: 0,
            switch: Timing::default(),
            slow: 0,
            over_blink: 0,
            open: Timing::default(),
            cold_photo: Timing::default(),
            cold_video: Timing::default(),
            video: Videos::default(),
            mem_peak: 0.0,
            idle_sum: 0.0,
            idle_n: 0,
            idle_max: 0.0,
            decode: BTreeMap::new(),
            sound_stopped: 0,
            flash: 0,
            errors: 0,
            saved: BTreeMap::new(),
            smaller_in: 0,
            smaller_out: 0,
            counts: BTreeMap::new(),
            hours: [0; 24],
            days: BTreeSet::new(),
            days_n: 0,
            busiest: None,
            longest: Streak::default(),
            tail: Streak::default(),
            folders: Vec::new(),
            stutters: Vec::new(),
            clips: Vec::new(),
            extra: Vec::new(),
        }
    }

    pub fn opens(&self) -> u64 {
        self.photos.saturating_add(self.videos).saturating_add(self.songs)
    }

    /// A day FastViewer was really used (a memory sample alone doesn't count): for streaks and "days used".
    pub fn used(&self) -> bool {
        self.opens() > 0 || self.video.n > 0
    }

    /// Whether anything at all was recorded (an empty delta is not written).
    pub fn is_empty(&self) -> bool {
        self.opens() == 0
            && self.switch.n() == 0
            && self.open.n() == 0
            && self.cold_photo.n() == 0
            && self.cold_video.n() == 0
            && self.video.n == 0
            && self.video.shown == 0
            && self.mem_peak == 0.0
            && self.idle_n == 0
            && self.decode.is_empty()
            && self.sound_stopped == 0
            && self.flash == 0
            && self.errors == 0
            && self.saved.is_empty()
            && self.counts.is_empty()
            && self.folders.is_empty()
            && self.clips.is_empty()
            && self.stutters.is_empty()
            && self.extra.is_empty()
            && self.days.is_empty()
            && self.days_n == 0
    }

    pub fn note_version(&mut self, v: &str) {
        if !v.is_empty() && !self.versions.iter().any(|x| x == v) {
            self.versions.push(v.to_string());
        }
    }

    /// Adds `o` into this block (same span or an older one being rolled up into this).
    pub fn merge(&mut self, o: &Block) {
        for v in &o.versions {
            self.note_version(v);
        }
        self.photos = self.photos.saturating_add(o.photos);
        self.videos = self.videos.saturating_add(o.videos);
        self.songs = self.songs.saturating_add(o.songs);
        self.switch.merge(&o.switch);
        self.slow = self.slow.saturating_add(o.slow);
        self.over_blink = self.over_blink.saturating_add(o.over_blink);
        self.open.merge(&o.open);
        self.cold_photo.merge(&o.cold_photo);
        self.cold_video.merge(&o.cold_video);
        let (a, b) = (&mut self.video, &o.video);
        a.n = a.n.saturating_add(b.n);
        a.stuttered = a.stuttered.saturating_add(b.stuttered);
        a.watched += b.watched;
        a.media += b.media;
        a.shown = a.shown.saturating_add(b.shown);
        a.dropped = a.dropped.saturating_add(b.dropped);
        a.music += b.music;
        self.mem_peak = self.mem_peak.max(o.mem_peak);
        self.idle_sum += o.idle_sum;
        self.idle_n = self.idle_n.saturating_add(o.idle_n);
        self.idle_max = self.idle_max.max(o.idle_max);
        add_map(&mut self.decode, &o.decode);
        self.sound_stopped = self.sound_stopped.saturating_add(o.sound_stopped);
        self.flash = self.flash.saturating_add(o.flash);
        self.errors = self.errors.saturating_add(o.errors);
        add_map(&mut self.saved, &o.saved);
        self.smaller_in = self.smaller_in.saturating_add(o.smaller_in);
        self.smaller_out = self.smaller_out.saturating_add(o.smaller_out);
        add_map(&mut self.counts, &o.counts);
        for h in 0..24 {
            self.hours[h] = self.hours[h].saturating_add(o.hours[h]);
        }
        self.days.extend(o.days.iter().copied());
        self.days_n = self.days_n.saturating_add(o.days_n);
        for f in &o.folders {
            match self.folders.iter_mut().find(|x| x.path.eq_ignore_ascii_case(&f.path)) {
                Some(x) => {
                    x.n = x.n.saturating_add(f.n);
                    x.slow = x.slow.saturating_add(f.slow);
                    x.worst = x.worst.max(f.worst);
                    x.watched += f.watched;
                    x.files = x.files.max(f.files);
                    if x.drive.is_empty() {
                        x.drive = f.drive.clone();
                    }
                }
                None => self.folders.push(f.clone()),
            }
        }
        for s in &o.stutters {
            match self.stutters.iter_mut().find(|x| x.path.eq_ignore_ascii_case(&s.path)) {
                Some(x) => {
                    x.dropped = x.dropped.saturating_add(s.dropped);
                    x.shown = x.shown.saturating_add(s.shown);
                    x.stall = x.stall.max(s.stall);
                    x.fps = x.fps.max(s.fps);
                }
                None => self.stutters.push(s.clone()),
            }
        }
        for (p, w) in &o.clips {
            match self.clips.iter_mut().find(|x| x.0.eq_ignore_ascii_case(p)) {
                Some(x) => x.1 += w,
                None => self.clips.push((p.clone(), *w)),
            }
        }
        if let Some(b) = o.busiest {
            if self.busiest.is_none_or(|x| b.1 > x.1) {
                self.busiest = Some(b);
            }
        }
        for l in &o.extra {
            if !self.extra.contains(l) {
                self.extra.push(l.clone());
            }
        }
    }

    /// Keeps the lists short: the folders that matter for problems (slow ones) and for fun (watched, used most).
    pub fn trim(&mut self, folders: usize, stutters: usize, clips: usize) {
        if self.folders.len() > folders {
            let mut keep: Vec<usize> = Vec::new();
            let by = |f: &dyn Fn(&Folder) -> f64, keep: &mut Vec<usize>, fl: &[Folder], n: usize| {
                let mut idx: Vec<usize> = (0..fl.len()).collect();
                idx.sort_by(|&a, &b| f(&fl[b]).total_cmp(&f(&fl[a])));
                for i in idx.into_iter().filter(|&i| f(&fl[i]) > 0.0).take(n) {
                    if !keep.contains(&i) {
                        keep.push(i);
                    }
                }
            };
            let third = folders.div_ceil(3);
            by(&|f| f.slow as f64, &mut keep, &self.folders, third);
            by(&|f| f.watched, &mut keep, &self.folders, third);
            by(&|f| f.n as f64, &mut keep, &self.folders, folders);
            keep.truncate(folders);
            keep.sort();
            let old = std::mem::take(&mut self.folders);
            self.folders = keep.into_iter().map(|i| old[i].clone()).collect();
        }
        self.stutters.sort_by(|a, b| b.dropped.cmp(&a.dropped).then(b.stall.total_cmp(&a.stall)));
        self.stutters.truncate(stutters);
        self.clips.sort_by(|a, b| b.1.total_cmp(&a.1));
        self.clips.truncate(clips);
    }

    /// The block as text (see the top of this file).
    pub fn write(&self, out: &mut String) {
        use std::fmt::Write;
        let head = match self.span {
            Span::Day(d) => format!("[{d}]"),
            Span::Month(y, m) => format!("[{y:04}-{m:02} month]"),
            Span::Before(d) => format!("[before {d}]"),
        };
        let _ = writeln!(out, "{head} {}", self.versions.join(","));
        if self.opens() > 0 {
            let _ = writeln!(out, "opens photo={} video={} song={}", self.photos, self.videos, self.songs);
        }
        timing(out, "switch", &self.switch, Some((self.slow, self.over_blink)));
        timing(out, "open", &self.open, None);
        timing(out, "cold.photo", &self.cold_photo, None);
        timing(out, "cold.video", &self.cold_video, None);
        let v = &self.video;
        if v.n > 0 || v.shown > 0 {
            let _ = writeln!(out, "video n={} stuttered={} watched={} media={} music={} shown={} dropped={}", v.n, v.stuttered, num(v.watched), num(v.media), num(v.music), v.shown, v.dropped);
        }
        if self.mem_peak > 0.0 || self.idle_n > 0 {
            let idle = if self.idle_n > 0 { self.idle_sum / self.idle_n as f64 } else { 0.0 };
            let _ = writeln!(out, "memory peak={} idle={} idlemax={} idlen={}", num(self.mem_peak), num(idle), num(self.idle_max), self.idle_n);
        }
        if self.sound_stopped + self.flash + self.errors > 0 || !self.decode.is_empty() {
            let fails: u64 = self.decode.values().sum();
            let _ = writeln!(out, "problems decode={fails} sound={} flash={} errors={}", self.sound_stopped, self.flash, self.errors);
        }
        map_line(out, "decode", &self.decode);
        map_line(out, "saved", &self.saved);
        if self.smaller_in > 0 {
            let _ = writeln!(out, "smaller in={} out={}", self.smaller_in, self.smaller_out);
        }
        map_line(out, "count", &self.counts);
        if self.hours.iter().any(|&h| h > 0) {
            let s: Vec<String> = (0..24).filter(|&h| self.hours[h] > 0).map(|h| format!("{h}={}", self.hours[h])).collect();
            let _ = writeln!(out, "hours {}", s.join(" "));
        }
        if !self.days.is_empty() {
            let s: Vec<String> = self.days.iter().map(|d| d.to_string()).collect();
            let _ = writeln!(out, "days {}", s.join(","));
        }
        if self.days_n > 0 {
            let _ = writeln!(out, "daycount n={}", self.days_n);
        }
        if let Some((d, n)) = self.busiest {
            let _ = writeln!(out, "busiest date={d} opens={n}");
        }
        if self.longest.len > 0 || self.tail.len > 0 {
            let (l, t) = (&self.longest, &self.tail);
            let _ = writeln!(out, "streak longest={} from={} to={} tail={} last={}", l.len, l.from, l.to, t.len, t.to);
        }
        for f in &self.folders {
            let _ = writeln!(out, "folder n={} slow={} worst={} watched={} files={} drive={} path={}", f.n, f.slow, num(f.worst), num(f.watched), f.files, or_dash(&f.drive), f.path);
        }
        for s in &self.stutters {
            let _ = writeln!(out, "stutter dropped={} shown={} stall={} fps={} drive={} path={}", s.dropped, s.shown, num(s.stall), num(s.fps), or_dash(&s.drive), s.path);
        }
        for (p, w) in &self.clips {
            let _ = writeln!(out, "clip watched={} path={p}", num(*w));
        }
        for l in &self.extra {
            let _ = writeln!(out, "{l}");
        }
    }

    /// Reads one line of a block. Returns false for a line it doesn't understand (the caller keeps it as `extra`
    /// when it looks like a line, skips it when it is damaged).
    pub fn read_line(&mut self, line: &str) -> bool {
        let (name, rest) = line.split_once(' ').unwrap_or((line, ""));
        let kv = Pairs::new(rest);
        match name {
            "opens" => {
                self.photos = kv.u("photo");
                self.videos = kv.u("video");
                self.songs = kv.u("song");
            }
            "switch" => {
                self.switch = kv.timing();
                self.slow = kv.u("slow");
                // (a file from before this count existed: the histogram's buckets wholly over 100 ms)
                self.over_blink = match kv.get("over100") {
                    Some(v) => v.parse().unwrap_or(0),
                    None => self.switch.over(BLINK_MS),
                };
            }
            "open" => self.open = kv.timing(),
            "cold.photo" => self.cold_photo = kv.timing(),
            "cold.video" => self.cold_video = kv.timing(),
            "video" => {
                self.video = Videos { n: kv.u("n"), stuttered: kv.u("stuttered"), watched: kv.f("watched"), media: kv.f("media"), music: kv.f("music"), shown: kv.u("shown"), dropped: kv.u("dropped") };
            }
            "memory" => {
                self.mem_peak = kv.f("peak");
                self.idle_n = kv.u("idlen");
                self.idle_sum = kv.f("idle") * self.idle_n as f64;
                self.idle_max = kv.f("idlemax");
            }
            "problems" => {
                self.sound_stopped = kv.u("sound");
                self.flash = kv.u("flash");
                self.errors = kv.u("errors");
            }
            "decode" => self.decode = kv.map(),
            "saved" => self.saved = kv.map(),
            "count" => self.counts = kv.map(),
            "smaller" => {
                self.smaller_in = kv.u("in");
                self.smaller_out = kv.u("out");
            }
            "hours" => {
                for (k, v) in kv.all() {
                    if let (Ok(h), Ok(n)) = (k.parse::<usize>(), v.parse::<u64>()) {
                        if h < 24 {
                            self.hours[h] = n;
                        }
                    }
                }
            }
            "days" => {
                self.days = rest.split(',').filter_map(|d| d.trim().parse::<u8>().ok()).filter(|&d| (1..=31).contains(&d)).collect();
            }
            "daycount" => self.days_n = kv.u("n"),
            "busiest" => {
                if let Some(d) = kv.get("date").and_then(Date::parse) {
                    self.busiest = Some((d, kv.u("opens")));
                }
            }
            "streak" => {
                let d = |k: &str| kv.get(k).and_then(Date::parse).unwrap_or_default();
                self.longest = Streak { len: kv.u("longest") as u32, from: d("from"), to: d("to") };
                let last = d("last");
                let tl = kv.u("tail") as u32;
                self.tail = Streak { len: tl, from: last.add(-(tl.max(1) as i64 - 1)), to: last };
            }
            "folder" => {
                let Some(path) = kv.path() else { return true };
                self.folders.push(Folder { path, n: kv.u("n"), slow: kv.u("slow"), worst: kv.f("worst"), watched: kv.f("watched"), files: kv.u("files"), drive: kv.word("drive") });
            }
            "stutter" => {
                let Some(path) = kv.path() else { return true };
                self.stutters.push(Stutter { path, dropped: kv.u("dropped"), shown: kv.u("shown"), stall: kv.f("stall"), fps: kv.f("fps"), drive: kv.word("drive") });
            }
            "clip" => {
                let Some(path) = kv.path() else { return true };
                self.clips.push((path, kv.f("watched")));
            }
            _ => return false,
        }
        true
    }
}

fn add_map(a: &mut BTreeMap<String, u64>, b: &BTreeMap<String, u64>) {
    for (k, v) in b {
        let e = a.entry(k.clone()).or_insert(0);
        *e = e.saturating_add(*v);
    }
}

fn or_dash(s: &str) -> &str {
    if s.is_empty() { "-" } else { s }
}

/// A number for the file: whole numbers without decimals, others with at most one (0.25 ms precision isn't needed:
/// the histogram keeps the distribution).
pub fn num(x: f64) -> String {
    if !x.is_finite() {
        return "0".into();
    }
    if (x - x.round()).abs() < 0.05 || x.abs() >= 1000.0 { format!("{}", x.round() as i64) } else { format!("{x:.1}") }
}

fn timing(out: &mut String, name: &str, t: &Timing, slow: Option<(u64, u64)>) {
    use std::fmt::Write;
    if t.n() == 0 {
        return;
    }
    let slow = slow.map(|(s, b)| format!(" slow={s} over100={b}")).unwrap_or_default();
    let _ = writeln!(out, "{name} n={}{slow} typical={} p90={} slowest={} hist={}", t.n(), num(t.typical()), num(t.p90()), num(t.max), t.hist.to_text());
}

fn map_line(out: &mut String, name: &str, m: &BTreeMap<String, u64>) {
    use std::fmt::Write;
    if m.is_empty() {
        return;
    }
    let s: Vec<String> = m.iter().map(|(k, v)| format!("{k}={v}")).collect();
    let _ = writeln!(out, "{name} {}", s.join(" "));
}

/// The "key=value" pairs of a line; `path=` takes the rest of the line.
struct Pairs<'a> {
    pairs: Vec<(&'a str, &'a str)>,
    path: Option<&'a str>,
}

impl<'a> Pairs<'a> {
    fn new(rest: &'a str) -> Pairs<'a> {
        let (head, path) = match rest.find("path=") {
            Some(i) if i == 0 || rest.as_bytes()[i - 1] == b' ' => (&rest[..i], Some(&rest[i + 5..])),
            _ => (rest, None),
        };
        let pairs = head.split_whitespace().filter_map(|p| p.split_once('=')).collect();
        Pairs { pairs, path }
    }
    fn get(&self, k: &str) -> Option<&'a str> {
        self.pairs.iter().find(|p| p.0 == k).map(|p| p.1)
    }
    fn u(&self, k: &str) -> u64 {
        self.get(k).and_then(|v| v.parse().ok()).unwrap_or(0)
    }
    fn f(&self, k: &str) -> f64 {
        self.get(k).and_then(|v| v.parse::<f64>().ok()).filter(|x| x.is_finite() && *x >= 0.0).map(|x| x.min(1e15)).unwrap_or(0.0)
    }
    fn word(&self, k: &str) -> String {
        match self.get(k) {
            Some("-") | None => String::new(),
            Some(w) => w.chars().filter(|c| c.is_ascii_alphanumeric()).take(12).collect(),
        }
    }
    fn timing(&self) -> Timing {
        let hist = self.get("hist").map(Hist::from_text).unwrap_or_default();
        let mut max = self.f("slowest");
        if hist.n() > 0 && max == 0.0 {
            max = hist.percentile(1.0);
        }
        Timing { hist, max }
    }
    fn map(&self) -> BTreeMap<String, u64> {
        self.pairs.iter().filter_map(|(k, v)| Some((k.to_string(), v.parse().ok()?))).collect()
    }
    fn all(&self) -> &[(&'a str, &'a str)] {
        &self.pairs
    }
    fn path(&self) -> Option<String> {
        self.path.map(|p| p.trim_end().to_string()).filter(|p| !p.is_empty())
    }
}
