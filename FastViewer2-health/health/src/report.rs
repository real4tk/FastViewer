// What people see: "Copy diagnostics" (a short English summary for a bug report, like the error report: no file or
// folder names, at most 1900 characters for one Discord message) and the fun stats for Settings > About.
use std::fmt::Write;

use crate::block::{Block, Span, Streak, Timing, SLOW_MS};
use crate::date::Date;
use crate::store::Log;

/// The file types FastViewer 2.0 opens: a file that couldn't be read is listed by its type only when it is one of
/// these (anything else is "other": a made-up extension could be a name).
pub const KNOWN_TYPES: &[&str] = &[".jpg", ".jpeg", ".jfif", ".jpe", ".png", ".bmp", ".gif", ".tif", ".tiff", ".ico", ".webp", ".heic", ".heif", ".avif", ".jxr", ".wdp", ".dng", ".mp4", ".m4v", ".mov", ".wmv", ".avi", ".mkv", ".3gp", ".3g2", ".mts", ".m2ts", ".ts", ".mpg", ".mpeg", ".asf", ".webm", ".mp3", ".m4a", ".aac", ".wav", ".flac", ".wma", ".ogg", ".opus"];

/// One Discord message (the error report uses the same limit).
pub const MAX_CHARS: usize = 1900;

fn grp(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

fn ms(x: f64) -> String {
    if x < 10.0 { format!("{x:.1} ms") } else if x < 10_000.0 { format!("{} ms", x.round() as i64) } else { format!("{:.1} s", x / 1000.0) }
}

fn pct(part: u64, of: u64) -> String {
    if of == 0 {
        return "0%".into();
    }
    let p = part as f64 * 100.0 / of as f64;
    if p == 0.0 { "0%".into() } else if p < 0.1 { "<0.1%".into() } else if p < 10.0 { format!("{p:.1}%") } else { format!("{}%", p.round() as i64) }
}

/// "a folder of 803 files on an SSD"
fn place(files: u64, drive: &str) -> String {
    let d = match drive {
        "ssd" => "an SSD",
        "hdd" => "a hard disk",
        "usb" => "a USB drive",
        "network" => "a network drive",
        "local" => "a local disk",
        "cd" => "a disc",
        "ram" => "a RAM disk",
        _ => "an unknown drive",
    };
    if files > 0 { format!("a folder of {} files on {d}", grp(files)) } else { format!("a folder on {d}") }
}

fn ext_of(path: &str) -> String {
    match path.rsplit_once('.') {
        Some((_, e)) if KNOWN_TYPES.contains(&format!(".{}", e.to_lowercase()).as_str()) => format!(".{}", e.to_lowercase()),
        _ => "other".into(),
    }
}

fn timing_line(t: &Timing) -> String {
    format!("typical {}, 90% within {}, slowest {}", ms(t.typical()), ms(t.p90()), ms(t.max))
}

/// The last `days` days (today included) summed up, plus a line per day for spotting the day (and version) a number
/// changed. Only what happened is listed; an empty log says so.
pub fn diagnostics_text(log: &Log, today: Date, version: &str, days: i64) -> String {
    let recent = log.recent_days(today, days);
    let mut s = String::new();
    let _ = writeln!(s, "```");
    let _ = writeln!(s, "FastViewer {version}: health log, last {days} days (only on this PC; no file names)");
    if recent.is_empty() {
        let _ = writeln!(s, "Nothing recorded in these days (the health log may be off).");
        let _ = writeln!(s, "```");
        return s;
    }
    let mut t = Block::new(Span::Day(today));
    for b in &recent {
        t.merge(b);
    }
    // (newest worst first: the summed list is in first-seen order)
    t.stutters.sort_by(|a, b| b.dropped.cmp(&a.dropped).then(b.stall.total_cmp(&a.stall)));
    let used = recent.iter().filter(|b| b.used()).count();
    let _ = writeln!(s, "Used on {used} of {days} days; versions: {}", if t.versions.is_empty() { "?".into() } else { t.versions.join(", ") });
    let _ = writeln!(s, "Opened: {} photos, {} videos, {} songs", grp(t.photos), grp(t.videos), grp(t.songs));
    if t.switch.n() > 0 {
        let _ = writeln!(s, "Switching: {} switches, {}; slow (over {} ms): {} ({})", grp(t.switch.n()), timing_line(&t.switch), SLOW_MS as i64, grp(t.slow), pct(t.slow, t.switch.n()));
        let mut slow: Vec<_> = t.folders.iter().filter(|f| f.slow > 0).collect();
        slow.sort_by(|a, b| (b.slow as f64 / b.n.max(1) as f64).total_cmp(&(a.slow as f64 / a.n.max(1) as f64)).then(b.slow.cmp(&a.slow)));
        for f in slow.iter().take(2) {
            let _ = writeln!(s, "  slow in {}: {} of {} switches (slowest {})", place(f.files, &f.drive), f.slow, grp(f.n), ms(f.worst));
        }
    }
    if t.open.n() > 0 {
        let _ = writeln!(s, "Opened from Explorer while running: {}x, {}", t.open.n(), timing_line(&t.open));
    }
    for (name, c) in [("photo", &t.cold_photo), ("video", &t.cold_video)] {
        if c.n() > 0 {
            let _ = writeln!(s, "Cold start to a {name}: {}x, typical {}, slowest {}", c.n(), ms(c.typical()), ms(c.max));
        }
    }
    let v = &t.video;
    if v.n > 0 || v.shown > 0 {
        let _ = writeln!(s, "Played: {} videos/songs, {}; {} stuttered; pictures dropped: {} of {} ({})", grp(v.n), hours_en(v.watched), v.stuttered, grp(v.dropped), grp(v.shown + v.dropped), pct(v.dropped, v.shown + v.dropped));
        for st in t.stutters.iter().take(2) {
            let fps = if st.fps > 0.0 { format!(" {} fps", st.fps.round() as i64) } else { String::new() };
            let stall = if st.stall > 0.0 { format!(", longest stand-still {}", ms(st.stall)) } else { String::new() };
            let _ = writeln!(s, "  worst: a{fps} {} video on {}: {} of {} dropped{stall}", ext_of(&st.path), drive_en(&st.drive), st.dropped, grp(st.shown + st.dropped));
        }
    }
    if t.mem_peak > 0.0 || t.idle_n > 0 {
        let idle = if t.idle_n > 0 { format!("; after idle typical {} MB, at most {} MB", (t.idle_sum / t.idle_n as f64).round() as i64, t.idle_max.round() as i64) } else { String::new() };
        let _ = writeln!(s, "Memory: highest {} MB{idle}", t.mem_peak.round() as i64);
    }
    let fails: u64 = t.decode.values().sum();
    let mut probs = Vec::new();
    if fails > 0 {
        let by: Vec<String> = t.decode.iter().map(|(k, v)| format!("{k} {v}")).collect();
        probs.push(format!("{fails} {} couldn't be read ({})", if fails == 1 { "file" } else { "files" }, by.join(", ")));
    }
    if t.sound_stopped > 0 {
        probs.push(format!("sound stopped {}x", t.sound_stopped));
    }
    if t.flash > 0 {
        probs.push(format!("flash frames {}", t.flash));
    }
    if t.errors > 0 {
        probs.push(format!("errors {} (see Copy error report)", t.errors));
    }
    let _ = writeln!(s, "Problems: {}", if probs.is_empty() { "none".to_string() } else { probs.join("; ") });
    // a line per day, newest first: switching typical / 90% / slowest / slow, memory
    let _ = writeln!(s, "Per day (switch typical/90%/slowest, slow, memory):");
    let mut lines = Vec::new();
    for b in &recent {
        let Span::Day(d) = b.span else { continue };
        let sw = if b.switch.n() > 0 { format!("{}/{}/{}, {}", ms(b.switch.typical()), ms(b.switch.p90()), ms(b.switch.max), b.slow) } else { "no switches".into() };
        let mem = if b.mem_peak > 0.0 { format!(", {} MB", b.mem_peak.round() as i64) } else { String::new() };
        let ver = if b.versions.len() == 1 && t.versions.len() > 1 { format!(" ({})", b.versions[0]) } else { String::new() };
        lines.push(format!("  {}: {sw}{mem}{ver}", d.short_en()));
    }
    for l in lines {
        if s.len() + l.len() + 8 > MAX_CHARS {
            break;
        }
        s.push_str(&l);
        s.push('\n');
    }
    let _ = writeln!(s, "```");
    if s.len() > MAX_CHARS {
        let mut cut = MAX_CHARS - 5;
        while !s.is_char_boundary(cut) {
            cut -= 1;
        }
        s.truncate(cut);
        s.push_str("\n```");
    }
    s
}

fn hours_en(secs: f64) -> String {
    if secs >= 3600.0 { format!("{:.1} h", secs / 3600.0) } else { format!("{} min", (secs / 60.0).round() as i64) }
}

fn drive_en(d: &str) -> &'static str {
    match d {
        "ssd" => "an SSD",
        "hdd" => "a hard disk",
        "usb" => "a USB drive",
        "network" => "a network drive",
        "local" => "a local disk",
        _ => "an unknown drive",
    }
}

// ---------------------------------------------------------------------------------------------- fun stats

/// Everything Settings > About shows under "Your stats" (numbers only: the app words them with fvlang).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Stats {
    /// The first day in the log ("since Dec 5, 2026").
    pub since: Option<Date>,
    pub days_used: u64,
    pub photos: u64,
    pub videos: u64,
    pub songs: u64,
    pub switches: u64,
    /// Share (0..1) of switches shown within 100 ms ("faster than a blink").
    pub blink_share: f64,
    /// Seconds of video and music played; the music part; seconds saved by watching faster than 1x.
    pub watched_secs: f64,
    pub music_secs: f64,
    pub saved_secs: f64,
    /// Most-watched folder (its name, the last part of the path) and clip (file name), with seconds.
    pub top_folder: Option<(String, f64)>,
    pub top_clip: Option<(String, f64)>,
    pub clips_saved: u64,
    pub gifs: u64,
    pub discord: u64,
    pub crops: u64,
    pub frames: u64,
    /// Bytes saved by "Smaller file".
    pub space_saved: u64,
    pub longest_streak: u32,
    pub streak_from: Option<Date>,
    pub streak_to: Option<Date>,
    /// Days in a row up to today (or yesterday, if not used yet today).
    pub current_streak: u32,
    pub busiest_day: Option<(Date, u64)>,
    /// The hour of the day most files were opened (0-23).
    pub favourite_hour: Option<u8>,
    pub rotations: u64,
    pub held_2x: u64,
}

impl Stats {
    pub fn files(&self) -> u64 {
        self.photos + self.videos + self.songs
    }
    pub fn is_empty(&self) -> bool {
        self.files() == 0 && self.watched_secs == 0.0
    }
}

fn last_part(path: &str) -> String {
    path.trim_end_matches(['\\', '/']).rsplit(['\\', '/']).next().unwrap_or(path).to_string()
}

pub fn stats(log: &Log, today: Date) -> Stats {
    let mut t = Block::new(Span::Day(today));
    let mut used: Vec<Date> = Vec::new();
    let mut before: Option<&Block> = None;
    let mut busiest: Option<(Date, u64)> = None;
    let mut better = |b: Option<(Date, u64)>| {
        if let Some(x) = b {
            if x.1 > 0 && busiest.is_none_or(|y| x.1 > y.1) {
                busiest = Some(x);
            }
        }
    };
    for b in &log.blocks {
        t.merge(b);
        match b.span {
            Span::Day(d) => {
                // a day dated after today (the clock was wrong once) counts in the totals, not in streaks
                if b.used() && d <= today {
                    used.push(d);
                }
                better(Some((d, b.opens())));
            }
            Span::Month(y, m) => {
                used.extend(b.days.iter().map(|&d| Date::new(y, m, d)));
                better(b.busiest);
            }
            Span::Before(_) => {
                before = Some(b);
                better(b.busiest);
            }
        }
    }
    used.sort();
    used.dedup();
    // streaks: what the before block carried, continued through the months and days kept
    let mut longest = before.map(|b| b.longest).unwrap_or_default();
    let mut run = before.map(|b| b.tail).unwrap_or_default();
    for &d in &used {
        if run.len > 0 && run.to.add(1) == d {
            run.len += 1;
            run.to = d;
        } else if run.len == 0 || d > run.to {
            run = Streak { len: 1, from: d, to: d };
        }
        if run.len > longest.len {
            longest = run;
        }
    }
    let current = if run.len > 0 && (run.to == today || run.to == today.add(-1)) { run.len } else { 0 };
    // folders and clips: `merge` already summed them over every block by path
    let top_folder = t.folders.iter().filter(|f| f.watched > 0.0).max_by(|a, b| a.watched.total_cmp(&b.watched)).map(|f| (last_part(&f.path), f.watched));
    let top_clip = t.clips.iter().filter(|c| c.1 > 0.0).max_by(|a, b| a.1.total_cmp(&b.1)).map(|c| (last_part(&c.0), c.1));
    let favourite_hour = (0..24).filter(|&h| t.hours[h] > 0).max_by_key(|&h| (t.hours[h], std::cmp::Reverse(h))).map(|h| h as u8);
    let n = t.switch.n();
    let blink = if n > 0 { 1.0 - t.over_blink.min(n) as f64 / n as f64 } else { 0.0 };
    let s = |k: &str| t.saved.get(k).copied().unwrap_or(0);
    let days_used = used.len() as u64 + before.map(|b| b.days_n).unwrap_or(0);
    Stats {
        since: log.first.or_else(|| log.blocks.first().map(|b| b.span.first_day())),
        days_used,
        photos: t.photos,
        videos: t.videos,
        songs: t.songs,
        switches: n,
        blink_share: blink,
        watched_secs: t.video.watched,
        music_secs: t.video.music,
        saved_secs: (t.video.media - t.video.watched).max(0.0),
        top_folder,
        top_clip,
        clips_saved: s("clip") + s("smaller") + s("compatible") + s("replace"),
        gifs: s("gif"),
        discord: s("discord"),
        crops: s("crop"),
        frames: s("frame"),
        space_saved: t.smaller_in.saturating_sub(t.smaller_out),
        longest_streak: longest.len,
        streak_from: (longest.len > 0).then_some(longest.from),
        streak_to: (longest.len > 0).then_some(longest.to),
        current_streak: current,
        busiest_day: busiest,
        favourite_hour,
        rotations: t.counts.get("rotate").copied().unwrap_or(0),
        held_2x: t.counts.get("hold").copied().unwrap_or(0),
    }
}
