// 1.x's loudness store, %LOCALAPPDATA%\FastViewer\loudness.txt (Loudness.cs FromDisk / ToDisk), read and added to in
// place so a file measured by either version isn't measured again by the other:
//
//   "<lufs>|<peak>|<seconds>|file <path>|<size>|<ticks>"   lufs "0.##" or "-" (silent), peak "0.####", seconds "0.#"
//
// <ticks> is the file's last-write time as .NET DateTime ticks (100 ns since 0001-01-01 UTC) = Windows FILETIME +
// 504911232000000000. Keys compare ignoring case; the last line of a key wins. Lines are only ever appended; when the
// file holds more than 5000 measurements it is emptied first (1.x: "then it starts over").
use crate::lists::same_path;
use crate::netfmt::{fmt_upto, parse_double};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

pub const MAX_KEPT: usize = 5000;
const TICKS_AT_1601: u64 = 504_911_232_000_000_000;

pub fn file() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_default().join("FastViewer").join("loudness.txt")
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Measured {
    /// Integrated loudness; -inf = silent.
    pub lufs: f64,
    /// Sample peak, 0..1.
    pub peak: f64,
    /// Seconds counted.
    pub secs: f64,
}

/// 1.x's key of a file: "<path as opened>|<size>|<last write ticks>". None when the file can't be read.
pub fn key_of(file: &str) -> Option<String> {
    let m = std::fs::metadata(file).ok()?;
    Some(format!("{file}|{}|{}", m.len(), ticks(&m)?))
}

#[cfg(windows)]
fn ticks(m: &std::fs::Metadata) -> Option<u64> {
    use std::os::windows::fs::MetadataExt;
    Some(m.last_write_time() + TICKS_AT_1601)
}

#[cfg(not(windows))]
fn ticks(m: &std::fs::Metadata) -> Option<u64> {
    let d = m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    Some(d.as_secs() * 10_000_000 + d.subsec_nanos() as u64 / 100 + 621_355_968_000_000_000)
}

/// "lufs|peak|seconds" as 1.x writes it.
pub fn value_text(m: &Measured) -> String {
    let l = if m.lufs.is_finite() { fmt_upto(m.lufs, 2) } else { "-".into() };
    format!("{l}|{}|{}", fmt_upto(m.peak, 4), fmt_upto(m.secs, 1))
}

/// 1.x's reading of a value ("-" = silent); None where 1.x's double.Parse would fail.
pub fn parse_value(v: &str) -> Option<Measured> {
    let p: Vec<&str> = v.split('|').collect();
    if p.len() < 3 {
        return None;
    }
    let lufs = if p[0] == "-" { f64::NEG_INFINITY } else { parse_double(p[0])? };
    Some(Measured { lufs, peak: parse_double(p[1])?, secs: parse_double(p[2])? })
}

/// Everything in the file: key (upper-cased for lookups) -> (key as written, value text). Last line wins.
pub fn read(f: &Path) -> HashMap<String, (String, String)> {
    let mut out = HashMap::new();
    let Ok(b) = std::fs::read(f) else { return out };
    let doc = crate::ini::Doc::parse(&b);
    for l in doc.lines() {
        if let Some(cut) = l.find("|file ").filter(|c| *c > 0) {
            let key = &l[cut + 6..];
            out.insert(fold(key), (key.to_string(), l[..cut].to_string()));
        }
    }
    out
}

fn fold(k: &str) -> String {
    k.chars()
        .map(|c| {
            let mut u = c.to_uppercase();
            match (u.next(), u.next()) {
                (Some(x), None) => x,
                _ => c,
            }
        })
        .collect()
}

/// A loudness store as 2.0 would hold it: read once, looked up in memory, every new measurement appended.
pub struct Store {
    pub file: PathBuf,
    known: Option<HashMap<String, (String, String)>>,
}

impl Store {
    pub fn new(file: PathBuf) -> Store {
        Store { file, known: None }
    }

    fn known(&mut self) -> &mut HashMap<String, (String, String)> {
        if self.known.is_none() {
            self.known = Some(read(&self.file));
        }
        self.known.as_mut().unwrap()
    }

    /// The measurement kept for this file as it is now (same size and date), if any.
    pub fn get(&mut self, file: &str) -> Option<Measured> {
        let k = key_of(file)?;
        self.get_key(&k)
    }

    pub fn get_key(&mut self, key: &str) -> Option<Measured> {
        let (_, v) = self.known().get(&fold(key))?;
        parse_value(v)
    }

    /// Keeps a new measurement (appended; the file is emptied first when it holds more than 5000).
    pub fn put(&mut self, file: &str, m: &Measured) -> std::io::Result<()> {
        let Some(k) = key_of(file) else { return Ok(()) };
        self.put_key(&k, m)
    }

    pub fn put_key(&mut self, key: &str, m: &Measured) -> std::io::Result<()> {
        use std::io::Write;
        let value = value_text(m);
        let f = self.file.clone();
        if let Some(d) = f.parent() {
            std::fs::create_dir_all(d)?;
        }
        let known = self.known();
        if known.len() > MAX_KEPT {
            known.clear();
            std::fs::write(&f, b"")?;
        }
        known.insert(fold(key), (key.to_string(), value.clone()));
        let mut h = std::fs::OpenOptions::new().create(true).append(true).open(&f)?;
        h.write_all(format!("{value}|file {key}\r\n").as_bytes())
    }
}

/// A 2.0 beta's measurements (%LOCALAPPDATA%\FastViewer2\loudness.txt: "lufs|peak|seconds|path|size|unix ms",
/// lower case) added to 1.x's store, once, for files that still exist with that size and date and that 1.x's store
/// doesn't know yet. Returns how many were added.
pub fn take_in_beta(beta: &Path, v1: &Path) -> std::io::Result<usize> {
    let Ok(text) = std::fs::read_to_string(beta) else { return Ok(0) };
    let mut store = Store::new(v1.to_path_buf());
    let mut n = 0;
    for l in text.lines() {
        let p: Vec<&str> = l.splitn(4, '|').collect();
        if p.len() != 4 {
            continue;
        }
        let (Ok(lufs), Ok(peak), Ok(secs)) = (p[0].parse::<f64>(), p[1].parse::<f64>(), p[2].parse::<f64>()) else { continue };
        // the key: "path|size|ms" (the path itself may hold no '|': Windows doesn't allow it)
        let mut k = p[3].rsplitn(3, '|');
        let (Some(ms), Some(size), Some(path)) = (k.next(), k.next(), k.next()) else { continue };
        let Ok(meta) = std::fs::metadata(path) else { continue };
        let now_ms = meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_millis().to_string());
        if size != meta.len().to_string() || now_ms.as_deref() != Some(ms) {
            continue; // changed since: measure it again
        }
        let Some(key) = key_of(path) else { continue };
        if store.get_key(&key).is_some() {
            continue;
        }
        store.put_key(&key, &Measured { lufs, peak, secs })?;
        n += 1;
    }
    Ok(n)
}

/// Same file name in 1.x's store's sense (used by tests).
pub fn same_key(a: &str, b: &str) -> bool {
    same_path(a, b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_like_1x() {
        assert_eq!(value_text(&Measured { lufs: -14.705, peak: 0.93234, secs: 45.34 }), "-14.71|0.9323|45.3");
        assert_eq!(value_text(&Measured { lufs: f64::NEG_INFINITY, peak: 0.0, secs: 3.0 }), "-|0|3");
        assert_eq!(parse_value("-5.21|0.9507|7.4"), Some(Measured { lufs: -5.21, peak: 0.9507, secs: 7.4 }));
        assert_eq!(parse_value("-|0|3").unwrap().lufs, f64::NEG_INFINITY);
    }

    #[test]
    fn store_round_trip() {
        let d = std::env::temp_dir().join(format!("fvmigrate-loud-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let media = d.join("Clip.mp4");
        std::fs::write(&media, b"abc").unwrap();
        let f = d.join("loudness.txt");
        let m = Measured { lufs: -20.0, peak: 0.5, secs: 10.0 };
        let p = media.to_string_lossy().to_string();
        let mut s = Store::new(f.clone());
        assert_eq!(s.get(&p), None);
        s.put(&p, &m).unwrap();
        let line = std::fs::read_to_string(&f).unwrap();
        assert!(line.starts_with(&format!("-20|0.5|10|file {p}|3|")), "{line}");
        assert!(line.ends_with("\r\n"));
        // a fresh store (another window, or 1.x) finds it, in other capitals too
        let mut s2 = Store::new(f.clone());
        assert_eq!(s2.get(&p.to_uppercase()), Some(m));
        // the ticks are .NET's: around now
        let ticks: u64 = line.trim_end().rsplit('|').next().unwrap().parse().unwrap();
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() * 10_000_000 + 621_355_968_000_000_000;
        assert!(ticks.abs_diff(now) < 3_600 * 10_000_000, "{ticks} vs {now}");
    }
}
