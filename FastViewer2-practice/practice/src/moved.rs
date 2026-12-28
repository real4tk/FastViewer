//! A saved word's video that is not where it was: renamed ("S01E01.mp4" got its episode title) or put in another folder
//! close by. Only looks at names; the app then checks the subtitle line, so a wrong episode is never played.
use std::path::{Path, PathBuf};

const VIDEOS: &[&str] = &["mp4", "m4v", "mov", "wmv", "avi", "mkv", "ts", "m2ts", "mts", "mpg", "mpeg", "webm"];

/// "Dexter - S02E01 - It's Alive!" -> ("dexter", 2, 1)
fn episode(stem: &str) -> Option<(String, u32, u32)> {
    let low = stem.to_lowercase();
    let b = low.as_bytes();
    (0..b.len()).filter(|&i| b[i] == b's' && low.is_char_boundary(i)).find_map(|i| {
        let digits = |from: usize| b[from..].iter().take(3).take_while(|c| c.is_ascii_digit()).count();
        let n = digits(i + 1);
        if n == 0 || b.get(i + 1 + n) != Some(&b'e') || (i > 0 && b[i - 1].is_ascii_alphanumeric()) {
            return None;
        }
        let m = digits(i + 2 + n);
        let ep = low.get(i + 2 + n..i + 2 + n + m)?.parse().ok()?;
        Some((low[..i].chars().filter(|c| c.is_alphanumeric()).collect(), low[i + 1..i + 1 + n].parse().ok()?, ep))
    })
}

/// Files that may be `file` now, likeliest first: (path, the name is still the same). Looks in the nearest folder above
/// it that still exists (at most two up) and two levels down from there; at most 5000 entries.
pub fn candidates(file: &Path) -> Vec<(PathBuf, bool)> {
    let Some(name) = file.file_name().map(|n| n.to_string_lossy().to_lowercase()) else { return Vec::new() };
    let Some(root) = file.ancestors().skip(1).take(3).find(|d| d.parent().is_some() && d.is_dir()) else { return Vec::new() };
    let want = file.file_stem().and_then(|s| episode(&s.to_string_lossy()));
    let mut out = Vec::new();
    let mut left = 5000;
    look(root, 2, &mut left, &mut |p| {
        let same = p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase() == name);
        let ext = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
        if same || VIDEOS.contains(&ext.as_str()) && want.is_some() && p.file_stem().and_then(|s| episode(&s.to_string_lossy())) == want {
            out.push((p, same));
        }
    });
    out.sort_by_key(|(p, same)| (!same, p.clone()));
    out.truncate(8);
    out
}

fn look(dir: &Path, deep: u32, left: &mut i32, f: &mut dyn FnMut(PathBuf)) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    let mut dirs = Vec::new();
    for e in rd.flatten() {
        *left -= 1;
        if *left < 0 {
            return;
        }
        match e.file_type() {
            Ok(t) if t.is_dir() => dirs.push(e.path()),
            Ok(_) => f(e.path()),
            _ => {}
        }
    }
    if deep > 0 {
        dirs.into_iter().for_each(|d| look(&d, deep - 1, left, f));
    }
}

/// Is this subtitle line the saved one? Only letters and digits count (a tidied file has other commas and breaks).
pub fn same_line(a: &str, b: &str) -> bool {
    let n = |s: &str| crate::words::key(s).chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    let (a, b) = (n(a), n(b));
    let (short, long) = if a.len() < b.len() { (&a, &b) } else { (&b, &a) };
    !short.is_empty() && (short == long || short.chars().count() >= 8 && long.contains(short.as_str()))
}
