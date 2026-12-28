// The health log file: read it, add what was recorded since the last write, sum up old days, keep it small, write it
// back. Every write is "read + add + write" under a lock, so two FastViewer processes (an update hand-over, a test
// copy) never lose each other's numbers, and the file is replaced in one step (a crash mid-write leaves the old one).
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::block::{caps, Block, Span, Streak};
use crate::date::Date;

/// Days kept one by one; older days are summed up per month. Months kept; older months go into one "before" block.
pub const KEEP_DAYS: i64 = 30;
pub const KEEP_MONTHS: i32 = 12;
/// The file never grows past this (a day of heavy use is ~1.5 KB; 30 days + 12 months fit in ~40 KB).
pub const LIMIT: usize = 64 * 1024;
/// A file bigger than this was not written by FastViewer: only its start is read.
const READ_MAX: u64 = 1 << 20;

const HEADER: &str = "# FastViewer health log: how FastViewer ran on this PC, day by day. It stays on this PC and is never sent.\n\
# Settings > About > Copy diagnostics copies a short summary of it for a bug report. Delete this file to start over.\n\
# Times in ms, memory in MB (Task Manager's number), watched time in seconds; older days are summed up per month.\n";

#[derive(Clone, Debug, PartialEq)]
pub struct Log {
    pub first: Option<Date>,
    /// Older first.
    pub blocks: Vec<Block>,
}

impl Log {
    pub fn new() -> Log {
        Log { first: None, blocks: Vec::new() }
    }

    pub fn parse(text: &str) -> Log {
        let mut log = Log::new();
        let mut cur: Option<Block> = None;
        for raw in text.lines() {
            let line = raw.trim_end();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("format=") {
                if let Some(f) = rest.split_whitespace().find_map(|p| p.strip_prefix("first=")) {
                    log.first = Date::parse(f);
                }
                continue;
            }
            if line.starts_with('[') {
                if let Some(b) = cur.take() {
                    log.put(b);
                }
                cur = parse_head(line);
                continue;
            }
            let Some(b) = cur.as_mut() else { continue };
            if !b.read_line(line) && line.len() < 400 && line.contains('=') && !line.chars().any(|c| c.is_control()) {
                b.extra.push(line.to_string());
            }
        }
        if let Some(b) = cur.take() {
            log.put(b);
        }
        log
    }

    /// Adds a block (a second block for the same span is added into the first).
    pub fn put(&mut self, b: Block) {
        if let Some(x) = self.blocks.iter_mut().find(|x| x.span == b.span) {
            x.merge(&b);
        } else {
            let at = self.blocks.iter().position(|x| x.span.key() > b.span.key()).unwrap_or(self.blocks.len());
            self.blocks.insert(at, b);
        }
    }

    pub fn to_text(&self) -> String {
        let mut s = String::with_capacity(16 * 1024);
        s.push_str(HEADER);
        let first = self.first.or_else(|| self.blocks.first().map(|b| b.span.first_day()));
        match first {
            Some(f) => s.push_str(&format!("format=1 first={f}\n")),
            None => s.push_str("format=1\n"),
        }
        for b in &self.blocks {
            s.push('\n');
            b.write(&mut s);
        }
        s
    }

    /// Sums up days older than `keep_days` into their month and months older than `keep_months` into "before".
    pub fn roll_up(&mut self, today: Date, keep_days: i64, keep_months: i32) {
        let cut_day = today.add(-keep_days);
        let old: Vec<Block> = extract(&mut self.blocks, |b| matches!(b.span, Span::Day(d) if d <= cut_day));
        for day in old {
            let Span::Day(d) = day.span else { continue };
            let mut m = Block::new(Span::Month(d.y, d.m));
            m.merge(&day);
            if day.used() {
                m.days.insert(d.d);
            }
            if day.opens() > 0 {
                m.busiest = Some((d, day.opens()));
            }
            let (f, s, c) = caps(&m.span);
            self.put(m);
            if let Some(x) = self.blocks.iter_mut().find(|x| x.span == Span::Month(d.y, d.m)) {
                x.trim(f, s, c);
            }
        }
        let cut_month = today.month_index() - keep_months;
        let mut months: Vec<Block> = extract(&mut self.blocks, |b| matches!(b.span, Span::Month(y, m) if Date::new(y, m, 1).month_index() <= cut_month));
        if months.is_empty() {
            return;
        }
        months.sort_by_key(|b| b.span.key());
        let mut before = match extract(&mut self.blocks, |b| matches!(b.span, Span::Before(_))).pop() {
            Some(b) => b,
            None => Block::new(Span::Before(Date::new(1970, 1, 1))),
        };
        for m in months {
            let Span::Month(y, mo) = m.span else { continue };
            for &d in &m.days {
                let date = Date::new(y, mo, d);
                if before.tail.len > 0 && before.tail.to.add(1) == date {
                    before.tail.len += 1;
                    before.tail.to = date;
                } else if before.tail.to < date || before.tail.len == 0 {
                    before.tail = Streak { len: 1, from: date, to: date };
                }
                if before.tail.len > before.longest.len {
                    before.longest = before.tail;
                }
            }
            before.days_n += m.days.len() as u64;
            before.merge(&m);
            before.days.clear();
            let next = Date::new(y, mo, 1).add(32);
            let end = Date::new(next.y, next.m, 1);
            if let Span::Before(d) = before.span {
                if end > d {
                    before.span = Span::Before(end);
                }
            }
        }
        let (f, s, c) = caps(&before.span);
        before.trim(f, s, c);
        self.put(before);
    }

    /// Keeps the text under `limit`: fewer days kept one by one, then fewer months, then shorter lists.
    pub fn fit(&mut self, today: Date, limit: usize) {
        if self.to_text().len() <= limit {
            return;
        }
        for kd in [14, 7, 3, 1, 0] {
            self.roll_up(today, kd, KEEP_MONTHS);
            if self.to_text().len() <= limit {
                return;
            }
        }
        for km in [6, 3, 1, 0] {
            self.roll_up(today, 0, km);
            if self.to_text().len() <= limit {
                return;
            }
        }
        for b in &mut self.blocks {
            b.trim(3, 2, 3);
            b.extra.clear();
        }
        while self.to_text().len() > limit {
            match self.blocks.iter().position(|b| !matches!(b.span, Span::Before(_))) {
                Some(i) if self.blocks.len() > 1 => {
                    self.blocks.remove(i);
                }
                _ => break,
            }
        }
    }

    /// Every day block, newest first, that lies within `days` days before `today` (today included).
    pub fn recent_days(&self, today: Date, days: i64) -> Vec<&Block> {
        let from = today.add(-(days - 1));
        let mut v: Vec<&Block> = self.blocks.iter().filter(|b| matches!(b.span, Span::Day(d) if d >= from && d <= today)).collect();
        v.reverse();
        v
    }
}

impl Default for Log {
    fn default() -> Self {
        Log::new()
    }
}

fn extract(v: &mut Vec<Block>, f: impl Fn(&Block) -> bool) -> Vec<Block> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < v.len() {
        if f(&v[i]) { out.push(v.remove(i)) } else { i += 1 }
    }
    out
}

fn parse_head(line: &str) -> Option<Block> {
    let end = line.find(']')?;
    let inner = &line[1..end];
    let versions: Vec<String> = line[end + 1..].split(',').map(|v| v.trim().to_string()).filter(|v| !v.is_empty() && v.len() < 40).collect();
    let span = if let Some(m) = inner.strip_suffix(" month") {
        let (y, mo) = m.split_once('-')?;
        let (y, mo): (i32, u8) = (y.parse().ok()?, mo.parse().ok()?);
        if !(1..=12).contains(&mo) || !Date::new(y, mo, 1).valid() {
            return None;
        }
        Span::Month(y, mo)
    } else if let Some(d) = inner.strip_prefix("before ") {
        Span::Before(Date::parse(d)?)
    } else {
        Span::Day(Date::parse(inner)?)
    };
    let mut b = Block::new(span);
    b.versions = versions;
    Some(b)
}

/// What one write did (for the measuring and the tool).
#[derive(Debug, Default, Clone)]
pub struct Written {
    pub bytes: usize,
    pub ms: f64,
    pub waited_ms: f64,
}

/// The lock beside the file: opened with no sharing and removed when closed, so a second process waits for it.
pub(crate) struct Lock(#[allow(dead_code)] std::fs::File);

pub(crate) fn lock(path: &Path, wait_ms: u64) -> std::io::Result<Lock> {
    use std::os::windows::fs::OpenOptionsExt;
    const DELETE: u32 = 0x0001_0000;
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const FILE_FLAG_DELETE_ON_CLOSE: u32 = 0x0400_0000;
    let lp = with_ext(path, "lock");
    let t0 = std::time::Instant::now();
    loop {
        match std::fs::OpenOptions::new().write(true).create(true).access_mode(GENERIC_WRITE | DELETE).share_mode(0).custom_flags(FILE_FLAG_DELETE_ON_CLOSE).open(&lp) {
            Ok(f) => return Ok(Lock(f)),
            Err(e) => {
                // sharing violation (32) or a lock being deleted (5): someone else is writing; wait a little
                let busy = matches!(e.raw_os_error(), Some(32) | Some(5));
                if !busy || t0.elapsed().as_millis() as u64 >= wait_ms {
                    return Err(e);
                }
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
        }
    }
}

pub fn with_ext(path: &Path, ext: &str) -> PathBuf {
    let mut s = path.as_os_str().to_os_string();
    s.push(".");
    s.push(ext);
    PathBuf::from(s)
}

/// Reads the log (a missing file is an empty log; a damaged one gives what can be read).
pub fn read(path: &Path) -> Log {
    try_read(path).unwrap_or_else(|_| Log::new())
}

/// Only a log that isn't there is an empty one: one that can't be read just now is an error (it was written over with
/// today's numbers alone: code review, Q6).
fn try_read(path: &Path) -> std::io::Result<Log> {
    let f = match std::fs::File::open(path) {
        Ok(f) => f,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Log::new()),
        Err(e) => return Err(e),
    };
    let mut bytes = Vec::new();
    f.take(READ_MAX).read_to_end(&mut bytes)?;
    Ok(Log::parse(&String::from_utf8_lossy(&bytes)))
}

/// Adds `deltas` (day blocks) to the file at `path`, sums up old days and writes it back in one step.
pub fn commit(path: &Path, deltas: &[Block], today: Date, limit: usize) -> std::io::Result<Written> {
    let t0 = std::time::Instant::now();
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let _l = lock(path, 2000)?;
    let waited = t0.elapsed().as_secs_f64() * 1000.0;
    let mut log = try_read(path)?;
    for d in deltas {
        if !d.is_empty() {
            log.put(d.clone());
        }
    }
    if log.first.is_none() {
        log.first = log.blocks.first().map(|b| b.span.first_day()).or(Some(today));
    }
    log.roll_up(today, KEEP_DAYS, KEEP_MONTHS);
    for b in &mut log.blocks {
        let (f, s, c) = caps(&b.span);
        b.trim(f, s, c);
    }
    log.fit(today, limit);
    let text = log.to_text();
    let tmp = with_ext(path, "tmp");
    {
        let mut f = std::fs::File::create(&tmp)?;
        f.write_all(text.as_bytes())?;
        f.sync_all()?;
    }
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    Ok(Written { bytes: text.len(), ms: t0.elapsed().as_secs_f64() * 1000.0, waited_ms: waited })
}
