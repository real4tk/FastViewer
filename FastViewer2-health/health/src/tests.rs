// The checks (cargo test --offline -p fvhealth). Only `recording_end_to_end` touches the global recorder; every
// other test works on blocks and logs directly, so they can run in parallel.
use std::path::{Path, PathBuf};

use crate::block::*;
use crate::date::Date;
use crate::hist::{self, Hist};
use crate::report;
use crate::store::{self, Log};

fn scratch(name: &str) -> PathBuf {
    let d = std::env::temp_dir().join("fvhealth-tests").join(format!("{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

/// A small random number source (no dependencies): xorshift.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn f(&mut self) -> f64 {
        (self.next() % 1_000_000) as f64 / 1_000_000.0
    }
}

#[test]
fn hist_buckets_and_percentiles() {
    let mut last = 0;
    for i in 0..20000 {
        let ms = i as f64 * 0.7;
        let b = hist::bucket(ms);
        assert!(b >= last, "buckets never go down");
        last = b;
        if b > 0 && b < hist::BUCKETS - 1 {
            assert!(ms <= hist::upper(b) + 1e-9 && ms > hist::upper(b - 1) - 1e-9, "{ms} in bucket {b}");
        }
    }
    assert_eq!(hist::bucket(0.0), 0);
    assert_eq!(hist::bucket(-3.0), 0);
    assert_eq!(hist::bucket(f64::NAN), 0);
    assert_eq!(hist::bucket(1e12), hist::BUCKETS - 1);
    // 1000 values 1..1000 ms: median ~500, p90 ~900, within the bucket width (~19 %)
    let mut h = Hist::default();
    for i in 1..=1000 {
        h.add(i as f64);
    }
    let (m, p) = (h.percentile(0.5), h.percentile(0.9));
    assert!((m / 500.0 - 1.0).abs() < 0.12, "median {m}");
    assert!((p / 900.0 - 1.0).abs() < 0.12, "p90 {p}");
    // counted "over": whole buckets above the line
    let over = h.over(100.0);
    assert!((880..=905).contains(&over), "over 100: {over}");
    assert_eq!(Hist::from_text(&h.to_text()), h);
    assert_eq!(Hist::from_text("x,3:1,999:5,4:a"), {
        let mut e = Hist::default();
        e.0[3] = 1;
        e
    });
}

#[test]
fn dates() {
    let d0 = Date::new(1999, 12, 31);
    let mut d = d0;
    for _ in 0..20000 {
        let n = d.add(1);
        assert_eq!(n.days(), d.days() + 1);
        assert!(n.valid());
        d = n;
    }
    assert_eq!(Date::new(2024, 2, 28).add(1), Date::new(2024, 2, 29));
    assert_eq!(Date::new(2026, 2, 28).add(1), Date::new(2026, 3, 1));
    assert_eq!(Date::parse("2026-12-05"), Some(Date::new(2026, 12, 5)));
    assert_eq!(Date::parse("2026-02-30"), None);
    assert_eq!(Date::parse("2026-12"), None);
    assert_eq!(Date::new(2026, 12, 5).to_string(), "2026-12-05");
}

fn rich(day: Date) -> Block {
    let mut b = Block::new(Span::Day(day));
    b.note_version("2.0.0-beta.1");
    b.photos = 500;
    b.videos = 290;
    b.songs = 22;
    for i in 0..799 {
        b.switch.add(0.5 + (i % 40) as f64 * 0.3);
    }
    b.switch.add(312.0);
    b.slow = 1;
    b.over_blink = 1;
    b.open.add(41.0);
    b.cold_photo.add(310.0);
    b.cold_photo.add(480.0);
    b.cold_video.add(355.0);
    b.video = Videos { n: 40, stuttered: 1, watched: 5400.0, media: 6100.0, music: 300.0, shown: 54000, dropped: 12 };
    b.mem_peak = 152.0;
    b.idle_sum = 90.0;
    b.idle_n = 2;
    b.idle_max = 50.0;
    b.decode.insert(".heic".into(), 1);
    b.decode.insert(".mkv".into(), 2);
    b.sound_stopped = 1;
    b.errors = 3;
    b.saved.insert("clip".into(), 3);
    b.saved.insert("smaller".into(), 1);
    b.smaller_in = 100_000_000;
    b.smaller_out = 40_000_000;
    b.counts.insert("rotate".into(), 4);
    b.hours[9] = 12;
    b.hours[23] = 300;
    b.folders.push(Folder { path: r"D:\Clips\My stuff = good".into(), n: 210, slow: 1, worst: 312.0, watched: 1200.0, files: 803, drive: "ssd".into() });
    b.folders.push(Folder { path: r"C:\Users\Someone\Pictures".into(), n: 589, slow: 0, worst: 30.0, watched: 0.0, files: 5000, drive: "hdd".into() });
    b.stutters.push(Stutter { path: r"D:\Clips\120 fps clip.mp4".into(), dropped: 9, shown: 1400, stall: 120.0, fps: 120.0, drive: "ssd".into() });
    b.clips.push((r"D:\Clips\best moment.mp4".into(), 900.0));
    b
}

#[test]
fn block_text_round_trip() {
    let b = rich(Date::new(2026, 12, 5));
    let mut s = String::new();
    b.write(&mut s);
    let log = Log::parse(&s);
    assert_eq!(log.blocks.len(), 1);
    let r = &log.blocks[0];
    assert_eq!(r, &b, "text:\n{s}");
    // a path with "=" and spaces survives; typical/p90 are written for people
    assert!(s.contains("path=D:\\Clips\\My stuff = good\n"));
    assert!(s.contains("switch n=800 slow=1 over100=1 typical="), "{s}");
}

#[test]
fn damaged_and_unknown_lines() {
    let text = "garbage before any block\nformat=1 first=2026-11-02\n[2026-12-05] 2.0.0\nopens photo=3 video=x song=1\nswitch n=2 hist=4:1,9:1 slowest=abc\nfuture.thing a=1 b=2\n\u{1}\u{2}broken=\nfolder n=3\n[2026-13-40] bad\nopens photo=99\n[2026-12-06]\nopens photo=1\n[2026-12-05]\nopens photo=2\n";
    let log = Log::parse(text);
    assert_eq!(log.first, Some(Date::new(2026, 11, 2)));
    assert_eq!(log.blocks.len(), 2, "the bad header's lines are skipped");
    let d5 = &log.blocks[0];
    assert_eq!(d5.photos, 5, "two blocks of the same day are added");
    assert_eq!(d5.videos, 0);
    assert_eq!(d5.songs, 1);
    assert_eq!(d5.switch.n(), 2);
    assert!(d5.switch.max > 0.0, "a missing slowest comes from the histogram");
    assert_eq!(d5.extra, vec!["future.thing a=1 b=2".to_string()], "unknown lines are kept; damaged ones dropped; a folder without a path dropped");
    assert!(d5.folders.is_empty());
    // written back, the kept line is still there
    assert!(log.to_text().contains("future.thing a=1 b=2"));
}

/// 400 days of use: days -> months -> before, nothing lost, streaks as counted by hand.
#[test]
fn roll_up_keeps_totals_and_streaks() {
    let today = Date::new(2026, 12, 5);
    let mut rng = Rng(7);
    let mut log = Log::new();
    let mut used = Vec::new();
    let (mut photos, mut sw, mut watched, mut busiest) = (0u64, 0u64, 0.0f64, (Date::default(), 0u64));
    for k in (0..400).rev() {
        let d = today.add(-k);
        // gaps: some days unused (a run of 17 days in a row ends 300 days ago)
        let skip = (k % 9 == 4 && !(283..=300).contains(&k)) || k % 23 == 0;
        if skip {
            continue;
        }
        let mut b = Block::new(Span::Day(d));
        b.photos = 1 + rng.next() % 50;
        b.hours[(rng.next() % 24) as usize] = b.photos;
        for _ in 0..(rng.next() % 30) {
            b.switch.add(rng.f() * 80.0);
        }
        b.video.n = 1;
        b.video.watched = 60.0;
        b.folders.push(Folder { path: format!(r"D:\F{}", rng.next() % 30), n: 2, watched: 60.0, ..Default::default() });
        photos += b.photos;
        sw += b.switch.n();
        watched += 60.0;
        if b.photos > busiest.1 {
            busiest = (d, b.photos);
        }
        used.push(d);
        log.put(b);
    }
    // brute force longest streak
    let mut longest = 0;
    let mut run = 0;
    for (i, d) in used.iter().enumerate() {
        run = if i > 0 && used[i - 1].add(1) == *d { run + 1 } else { 1 };
        longest = longest.max(run);
    }
    let before_text = log.to_text();
    log.roll_up(today, store::KEEP_DAYS, store::KEEP_MONTHS);
    let days = log.blocks.iter().filter(|b| matches!(b.span, Span::Day(_))).count();
    let months = log.blocks.iter().filter(|b| matches!(b.span, Span::Month(..))).count();
    let befores = log.blocks.iter().filter(|b| matches!(b.span, Span::Before(_))).count();
    assert!(days <= 30 && days >= 25, "days {days}");
    assert!(months <= 13 && months >= 11, "months {months}");
    assert_eq!(befores, 1);
    // read back from text: the same
    let again = Log::parse(&log.to_text());
    for l in [&log, &again] {
        let st = report::stats(l, today);
        assert_eq!(st.photos, photos);
        assert_eq!(st.switches, sw);
        assert!((st.watched_secs - watched).abs() < 1.0);
        assert_eq!(st.days_used, used.len() as u64);
        assert_eq!(st.longest_streak, longest, "longest streak");
        assert_eq!(st.busiest_day, Some(busiest));
    }
    assert!(log.to_text().len() < before_text.len());
    // rolling up again changes nothing
    let snap = log.clone();
    log.roll_up(today, store::KEEP_DAYS, store::KEEP_MONTHS);
    assert_eq!(log, snap);
}

#[test]
fn size_limit_holds() {
    let today = Date::new(2026, 12, 5);
    let mut log = Log::new();
    for k in 0..800 {
        let d = today.add(-k);
        let mut b = rich(d);
        for i in 0..40 {
            b.folders.push(Folder { path: format!(r"D:\a very long folder name that goes on and on\number {i} of many\{}", "x".repeat(150)), n: i, slow: i % 3, watched: i as f64, files: 10, drive: "ssd".into(), worst: 60.0 });
            b.clips.push((format!(r"D:\{}\clip {i}.mp4", "y".repeat(150)), i as f64));
            b.stutters.push(Stutter { path: format!(r"D:\{}\s{i}.mp4", "z".repeat(150)), dropped: i, shown: 100, ..Default::default() });
        }
        for i in 0..30 {
            b.extra.push(format!("future{i} x={}", "q".repeat(200)));
        }
        log.put(b);
    }
    let photos: u64 = log.blocks.iter().map(|b| b.photos).sum();
    log.roll_up(today, store::KEEP_DAYS, store::KEEP_MONTHS);
    log.fit(today, store::LIMIT);
    assert!(log.to_text().len() <= store::LIMIT);
    assert_eq!(report::stats(&log, today).photos, photos, "fit loses no counts");
    let dir = scratch("limit");
    let p = dir.join("health.txt");
    std::fs::write(&p, log.to_text()).unwrap();
    let w = store::commit(&p, &[rich(today)], today, store::LIMIT).unwrap();
    let photos = photos + 500;
    assert!(w.bytes <= store::LIMIT, "{} bytes", w.bytes);
    let back = store::read(&p);
    let st = report::stats(&back, today);
    assert_eq!(st.photos, photos, "summing up loses no counts");
    assert!(!dir.join("health.txt.tmp").exists() && !dir.join("health.txt.lock").exists(), "nothing left beside it");
}

#[test]
fn commits_from_two_writers_add_up() {
    let dir = scratch("two");
    let p = dir.join("health.txt");
    let today = Date::new(2026, 12, 5);
    let hs: Vec<_> = (0..2)
        .map(|w| {
            let p = p.clone();
            std::thread::spawn(move || {
                for i in 0..60 {
                    let mut b = Block::new(Span::Day(today.add(-(i % 3))));
                    b.photos = 1;
                    b.switch.add(1.0 + w as f64);
                    store::commit(&p, &[b], today, store::LIMIT).unwrap();
                }
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
    let st = report::stats(&store::read(&p), today);
    assert_eq!(st.photos, 120);
    assert_eq!(st.switches, 120);
}

#[test]
fn stats_words() {
    let today = Date::new(2026, 12, 5);
    let mut log = Log::new();
    for k in [0, 1, 2, 5, 6] {
        let mut b = rich(today.add(-k));
        if k == 6 {
            b.photos = 5000;
        }
        log.put(b);
    }
    let st = report::stats(&log, today);
    assert_eq!(st.current_streak, 3);
    assert_eq!(st.longest_streak, 3);
    assert_eq!(st.busiest_day, Some((today.add(-6), 5000 + 290 + 22)));
    assert_eq!(st.favourite_hour, Some(23));
    assert_eq!(st.top_folder, Some(("My stuff = good".into(), 6000.0)));
    assert_eq!(st.top_clip, Some(("best moment.mp4".into(), 4500.0)));
    assert_eq!(st.space_saved, 5 * 60_000_000);
    assert_eq!(st.clips_saved, 5 * 4);
    assert!((st.saved_secs - 5.0 * 700.0).abs() < 1e-6);
    assert!(st.blink_share > 0.99 && st.blink_share < 1.0);
    // yesterday counts for the current streak; two days ago doesn't
    let st2 = report::stats(&log, today.add(1));
    assert_eq!(st2.current_streak, 3);
    let st3 = report::stats(&log, today.add(2));
    assert_eq!(st3.current_streak, 0);
    assert!(report::stats(&Log::new(), today).is_empty());
}

#[test]
fn diagnostics_are_short_and_name_nothing() {
    let today = Date::new(2026, 12, 5);
    let mut log = Log::new();
    for k in 0..30 {
        let mut b = rich(today.add(-k));
        if k == 3 {
            b.versions = vec!["2.0.0-beta.2".into()];
        }
        log.put(b);
    }
    let s = report::diagnostics_text(&log, today, "2.0.0-beta.2", 7);
    assert!(s.len() <= report::MAX_CHARS, "{} chars", s.len());
    assert!(s.starts_with("```\n") && s.ends_with("```\n"));
    for bad in ["Clips", "My stuff", "Someone", "Pictures", "best moment", "120 fps clip", "D:\\", "C:\\"] {
        assert!(!s.contains(bad), "{bad} in:\n{s}");
    }
    for want in ["Switching: 5,600 switches", "slow in a folder of 803 files on an SSD", "Cold start to a photo", "Memory: highest 152 MB", ".heic 7", "Dec 5:", "Dec 1:", "a 120 fps .mp4 video on an SSD"] {
        assert!(s.contains(want), "{want} missing in:\n{s}");
    }
    assert!(!s.contains("Nov 28"), "7 days only");
    println!("{s}");
    let empty = report::diagnostics_text(&Log::new(), today, "2.0.0", 7);
    assert!(empty.contains("Nothing recorded"));
}

/// The real recorder: 8 threads switching while the writer writes; every count arrives exactly once.
#[test]
fn recording_end_to_end() {
    let dir = scratch("e2e");
    let p = dir.join("health.txt");
    let mut cfg = crate::Config::new("2.0.0-test");
    cfg.path = p.clone();
    cfg.write_every = std::time::Duration::from_millis(30);
    cfg.memory_every = std::time::Duration::from_millis(20);
    crate::start(cfg);
    let hs: Vec<_> = (0..8)
        .map(|t| {
            std::thread::spawn(move || {
                crate::folder(Path::new(&format!(r"C:\Test folder {t}")), 100 + t);
                for i in 0..20_000 {
                    crate::shown(if i % 2 == 0 { crate::Kind::Photo } else { crate::Kind::Video }, crate::How::Switch, if i % 1000 == 0 { 120.0 } else { 0.8 });
                }
                crate::played(&crate::Played { path: Path::new(&format!(r"C:\Test folder {t}\clip.mp4")), wall_secs: 30.0, media_secs: 60.0, frames_shown: 1000, frames_dropped: 10, fps: 60.0, ..Default::default() });
                crate::saved(crate::Saved::SmallerFile, 1000, 400);
            })
        })
        .collect();
    for h in hs {
        h.join().unwrap();
    }
    crate::shown(crate::Kind::Photo, crate::How::Cold, 250.0);
    crate::decode_failed(Path::new(r"C:\x\broken.HEIC"));
    // what must never spoil the totals or leak a name
    crate::shown(crate::Kind::Photo, crate::How::Switch, f64::NAN);
    crate::shown(crate::Kind::Photo, crate::How::Switch, f64::INFINITY);
    crate::played(&crate::Played { path: Path::new(r"C:\x\bad.mp4"), wall_secs: f64::INFINITY, media_secs: f64::NAN, ..Default::default() });
    crate::memory_after_idle(f64::NAN);
    crate::decode_failed(Path::new(r"C:\x\holiday.my-secret-name"));
    let long = format!(r"C:\{}", "long folder name ".repeat(40));
    crate::folder(Path::new(&long), 3);
    crate::shown(crate::Kind::Photo, crate::How::Switch, 1.0);
    // a thread that ends right after recording: its numbers still arrive
    std::thread::spawn(|| crate::saved(crate::Saved::Clip, 0, 0)).join().unwrap();
    crate::set_enabled(false);
    crate::shown(crate::Kind::Photo, crate::How::Switch, 1.0);
    crate::set_enabled(true);
    let _ = crate::flush().unwrap();
    let log = store::read(&p);
    let st = report::stats(&log, crate::sys::local_now().0);
    assert_eq!(st.switches, 160_003);
    assert_eq!(st.photos, 80_004);
    assert_eq!(st.clips_saved, 9, "8 smaller files + the ended thread's clip");
    assert_eq!(st.videos, 80_000);
    assert_eq!(st.space_saved, 8 * 600);
    assert!((st.watched_secs - 240.0).abs() < 1e-6, "{}", st.watched_secs);
    assert!((st.saved_secs - 240.0).abs() < 1e-6);
    let all: u64 = log.blocks.iter().map(|b| b.slow).sum();
    assert_eq!(all, 160);
    let d = log.blocks.last().unwrap();
    assert_eq!(d.over_blink, 160, "120 ms switches are over a blink; NaN and infinity count as 0");
    assert!(d.switch.max.is_finite() && d.video.watched.is_finite());
    assert_eq!(d.folders.len(), 9);
    assert!(d.folders.iter().all(|f| f.path.chars().count() <= crate::MAX_PATH_CHARS + 1), "paths kept short");
    assert_eq!(d.decode.get("other"), Some(&1), "{:?}", d.decode);
    assert!(!log.to_text().contains("secret"));
    assert!(d.folders.iter().filter(|f| f.path.starts_with(r"C:\Test")).all(|f| f.n == 20_000 && f.slow == 20 && f.watched == 30.0 && f.files >= 100 && !f.drive.is_empty()), "{:?}", d.folders);
    assert_eq!(d.decode.get(".heic"), Some(&1));
    assert!(d.mem_peak > 0.0, "the writer sampled memory");
    assert_eq!(d.stutters.len(), 5, "stutters kept: 5 of 8");
    assert_eq!(d.versions, vec!["2.0.0-test".to_string()]);
    let diag = crate::diagnostics("2.0.0-test");
    assert!(diag.contains("Switching: 160,003 switches"), "{diag}");
    crate::shutdown();
    assert!(!dir.join("health.txt.lock").exists());
    crate::clear().unwrap();
    assert!(!p.exists());
}

#[test]
fn review_fixes() {
    let today = Date::new(2026, 12, 5);
    // a day with only a memory sample is not a day used
    let mut log = Log::new();
    let mut mem = Block::new(Span::Day(Date::new(2026, 10, 2)));
    mem.mem_peak = 90.0;
    log.put(mem);
    let mut used = Block::new(Span::Day(Date::new(2026, 10, 3)));
    used.photos = 2;
    log.put(used);
    log.roll_up(today, store::KEEP_DAYS, store::KEEP_MONTHS);
    let m = log.blocks.iter().find(|b| b.span == Span::Month(2026, 10)).unwrap();
    assert_eq!(m.days.iter().copied().collect::<Vec<_>>(), vec![3]);
    assert_eq!(report::stats(&log, today).days_used, 1);

    // a day after today (a wrong clock once) doesn't stretch the current streak
    let mut log = Log::new();
    for k in [0i64, 1, 2] {
        let mut b = Block::new(Span::Day(today.add(-k)));
        b.photos = 1;
        log.put(b);
    }
    let mut future = Block::new(Span::Day(today.add(40)));
    future.photos = 1;
    log.put(future);
    let st = report::stats(&log, today);
    assert_eq!(st.current_streak, 3);
    assert_eq!(st.photos, 4);

    // old years read back; nonsense month headers don't
    let l = Log::parse("[1980-03 month]\nopens photo=5\n[0-1 month]\nopens photo=7\n[1975-02-01]\nopens photo=1\n");
    let photos: u64 = l.blocks.iter().map(|b| b.photos).sum();
    assert_eq!(photos, 6, "{l:?}");

    // fitting never drops the all-time block
    let mut log = Log::new();
    let mut before = Block::new(Span::Before(Date::new(2025, 1, 1)));
    before.photos = 1000;
    before.longest = Streak { len: 40, from: Date::new(2024, 1, 1), to: Date::new(2024, 2, 9) };
    log.put(before);
    for k in 0..5 {
        log.put(rich(today.add(-k)));
    }
    log.fit(today, 200);
    assert!(log.blocks.iter().any(|b| matches!(b.span, Span::Before(_)) && b.photos >= 1000 && b.longest.len == 40));

    // huge numbers from a damaged file stay at the top instead of wrapping
    let mut a = Block::new(Span::Day(today));
    a.photos = u64::MAX - 1;
    let mut b = Block::new(Span::Day(today));
    b.photos = 5;
    b.switch.hist.0[3] = u64::MAX;
    a.merge(&b);
    a.merge(&b);
    assert_eq!(a.photos, u64::MAX);
    assert_eq!(a.switch.hist.n(), u64::MAX);

    // the worst stutters come first in the diagnostics; types not known are "other"
    let mut d = Block::new(Span::Day(today));
    d.photos = 1;
    d.video.n = 3;
    d.stutters.push(Stutter { path: r"C:\a\x.mp4".into(), dropped: 2, shown: 100, fps: 30.0, ..Default::default() });
    d.stutters.push(Stutter { path: r"C:\a\y.mkv".into(), dropped: 90, shown: 100, fps: 60.0, ..Default::default() });
    d.stutters.push(Stutter { path: r"C:\a\z.secretword".into(), dropped: 50, shown: 100, fps: 60.0, ..Default::default() });
    let mut log = Log::new();
    log.put(d);
    let text = report::diagnostics_text(&log, today, "2.0.0", 30);
    let (i90, i50) = (text.find(": 90 of").unwrap_or(usize::MAX), text.find(": 50 of").unwrap_or(usize::MAX));
    assert!(i90 < i50 && i50 != usize::MAX, "{text}");
    assert!(!text.contains("secretword"), "{text}");

    // "faster than a blink" is exact, and never 100 % while one switch was slower
    let mut log = Log::new();
    let mut d = Block::new(Span::Day(today));
    d.photos = 1000;
    for _ in 0..999 {
        d.switch.add(1.0);
    }
    d.switch.add(101.0);
    d.over_blink = 1;
    log.put(d);
    let st = report::stats(&log, today);
    assert!(st.blink_share < 1.0 && st.blink_share > 0.998, "{}", st.blink_share);
    let back = Log::parse(&log.to_text());
    assert_eq!(back.blocks[0].over_blink, 1);
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
/// Q6 / P9
#[test]
fn q6_a_log_that_cant_be_read_is_not_empty() {
    use std::os::windows::fs::OpenOptionsExt;
    let p = scratch("q6").join("health.txt");
    let today = Date::new(2026, 12, 5);
    store::commit(&p, &[rich(today)], today, store::LIMIT).unwrap();
    assert_eq!(report::stats(&store::read(&p), today).photos, 500);
    let held = std::fs::OpenOptions::new().read(true).share_mode(4).open(&p).unwrap();
    let r = store::commit(&p, &[rich(today)], today, store::LIMIT);
    drop(held);
    println!("commit: {}", if r.is_ok() { "written" } else { "refused (nothing proven if the swap refused it)" });
    let photos = report::stats(&store::read(&p), today).photos;
    assert_eq!(photos, if r.is_ok() { 1000 } else { 500 }, "the old numbers stay");
}

