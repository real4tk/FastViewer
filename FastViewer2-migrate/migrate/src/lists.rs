// 1.x's three small lists, read and written in place in 1.x's exact format, so 1.x and 2.0 share them:
//
//   %APPDATA%\FastViewer\positions.txt  "seconds|path", seconds as "0.0", oldest first, the 300 most recent kept
//                                       (Playback.cs ReadPositionsFile / SavePositions)
//   %APPDATA%\FastViewer\rotations.txt  "degrees|size in bytes|path", most recent last, 1000 kept (Rotations.cs TurnMemory)
//   %APPDATA%\FastViewer\recent.txt     one path per line, newest first, 20 kept, UTF-8 without BOM, written through a
//                                       temporary file (Welcome.cs ReadRecent / RememberRecent / WriteRecent)
//
// Every change is read-change-write against what the file holds at that moment (as 1.x does), so 1.x windows and
// 2.0 windows don't undo each other's changes. Nothing is written when nothing changes. Paths compare like .NET's
// OrdinalIgnoreCase.
use crate::ini::{Doc, write_atomic};
use crate::netfmt::{fmt_fixed, parse_double, parse_int, parse_long};
use std::path::{Path, PathBuf};

pub const POSITIONS_KEPT: usize = 300;
pub const ROTATIONS_KEPT: usize = 1000;
pub const RECENT_KEPT: usize = 20;

/// The real files (1.x's folder).
pub fn real_folder() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default().join("FastViewer")
}

/// .NET's OrdinalIgnoreCase: each UTF-16 unit upper-cased on its own (simple mapping), then compared.
pub fn same_path(a: &str, b: &str) -> bool {
    fn up(s: &str) -> impl Iterator<Item = char> + '_ {
        s.chars().map(|c| {
            let mut u = c.to_uppercase();
            match (u.next(), u.next()) {
                (Some(x), None) => x,
                _ => c, // no single-letter capital (e.g. 'ß'): .NET leaves it as it is
            }
        })
    }
    up(a).eq(up(b))
}

/// The file's bytes before a change; None = there is no file. ONLY "not found" means empty: another program (a virus
/// scanner, a backup) holding the file for a moment is waited out (about 0.5 s), and a file that still can't be read is
/// an error, so nothing is written over it (code review, 21 Dec 2026: a 150 ms lock wiped a list of 200). A file 1.x is
/// writing at this moment (emptied, or cut off without a line end) gets another look too.
pub fn read_whole(f: &Path) -> std::io::Result<Option<Vec<u8>>> {
    let wait = || std::thread::sleep(std::time::Duration::from_millis(40));
    let mut half = 0;
    for n in 0.. {
        match std::fs::read(f) {
            Ok(b) if !b.ends_with(b"\n") && half < 2 && just_written(f) => {
                half += 1;
                wait();
            }
            Ok(b) => return Ok(Some(b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) if n >= 13 => return Err(e),
            Err(_) => wait(),
        }
    }
    unreachable!()
}

/// Changed in the last 2 seconds: only then can someone be writing it at this moment. (A list whose last entry went is
/// empty for good: every later change waited 80 ms for it on the window's thread; review of 22 Dec 2026.)
fn just_written(f: &Path) -> bool {
    std::fs::metadata(f).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_none_or(|e| e.as_secs_f64() < 2.0)
}

/// File.ReadAllLines: lines split at \r\n, \n or \r; BOM taken off.
fn lines_of(b: &[u8]) -> Vec<String> {
    Doc::parse(b).lines().map(String::from).collect()
}

/// The lines, just to look at them. Missing file = no lines; a file held by another program gets a few more tries
/// (under 0.1 s: this may be the window's thread). To change a list: `read_whole`.
fn read_lines(f: &Path) -> Vec<String> {
    try_read_lines(f).unwrap_or_default()
}

/// `read_lines`, or why the file can't be read now.
fn try_read_lines(f: &Path) -> std::io::Result<Vec<String>> {
    for n in 0.. {
        match std::fs::read(f) {
            Ok(b) => return Ok(lines_of(&b)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) if n >= 3 => return Err(e),
            Err(_) => std::thread::sleep(std::time::Duration::from_millis(25)),
        }
    }
    unreachable!()
}

/// File.WriteAllLines(path, lines): UTF-8 without BOM, every line ended by CRLF.
fn lines_bytes(lines: impl Iterator<Item = String>) -> Vec<u8> {
    let mut s = String::new();
    for l in lines {
        s += &l;
        s += "\r\n";
    }
    s.into_bytes()
}

fn write(f: &Path, bytes: &[u8]) -> std::io::Result<()> {
    if let Some(d) = f.parent() {
        std::fs::create_dir_all(d)?;
    }
    write_atomic(f, bytes)
}

// ------------------------------------------------------------------------------------------------ positions

pub mod positions {
    use super::*;

    pub fn file() -> PathBuf {
        real_folder().join("positions.txt")
    }

    /// Oldest first, as 1.x reads it: lines without '|' at index > 0 or without a number before it are skipped.
    pub fn read(f: &Path) -> Vec<(f64, String)> {
        of(read_lines(f))
    }

    fn of(lines: Vec<String>) -> Vec<(f64, String)> {
        lines
            .into_iter()
            .filter_map(|l| {
                let bar = l.find('|').filter(|b| *b > 0)?;
                let sec = parse_double(&l[..bar])?;
                Some((sec, l[bar + 1..].to_string()))
            })
            .collect()
    }

    /// Where to continue a file (the last line of the file counts, as 1.x's dictionary does).
    pub fn get(f: &Path, file: &str) -> Option<f64> {
        read(f).into_iter().rev().find(|(_, p)| same_path(p, file)).map(|(s, _)| s)
    }

    /// Several changes at once (oldest first; None = forget the file), merged into what the file holds now, as
    /// 1.x's SavePositions does. Returns false when there was nothing to write.
    pub fn apply(f: &Path, changes: &[(String, Option<f64>)]) -> std::io::Result<bool> {
        if changes.is_empty() {
            return Ok(false);
        }
        // (two windows closing at once: the second wrote over what the first had just added: second code review, B2)
        static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(|e| e.into_inner());
        let before = read_whole(f)?;
        let mut list = of(lines_of(before.as_deref().unwrap_or_default()));
        for (p, s) in changes {
            list.retain(|(_, x)| !same_path(x, p));
            if let Some(s) = s {
                list.push((*s, p.clone())); // at the end = most recent
            }
        }
        let start = list.len().saturating_sub(POSITIONS_KEPT);
        let bytes = lines_bytes(list[start..].iter().map(|(s, p)| format!("{}|{p}", fmt_fixed(*s, 1))));
        if before.as_deref() == Some(&bytes[..]) || (before.is_none() && list.is_empty()) {
            return Ok(false);
        }
        write(f, &bytes)?;
        Ok(true)
    }

    pub fn set(f: &Path, file: &str, secs: Option<f64>) -> std::io::Result<bool> {
        apply(f, &[(file.to_string(), secs)])
    }
}

// ------------------------------------------------------------------------------------------------ rotations

pub mod rotations {
    use super::*;

    pub fn file() -> PathBuf {
        real_folder().join("rotations.txt")
    }

    /// (degrees, size, path), most recent last; lines 1.x would skip are skipped.
    pub fn read(f: &Path) -> Vec<(i32, i64, String)> {
        try_read(f).unwrap_or_default()
    }

    /// The same, or why the file can't be read now (never "no turns" for a file another program holds).
    pub fn try_read(f: &Path) -> std::io::Result<Vec<(i32, i64, String)>> {
        Ok(raw(try_read_lines(f)?).into_iter().map(|(d, s, p)| (parse_int(&d).unwrap(), parse_long(&s).unwrap(), p)).collect())
    }

    /// The valid lines with their numbers as written (1.x writes a kept line's text back as it read it).
    fn raw(lines: Vec<String>) -> Vec<(String, String, String)> {
        lines
            .into_iter()
            .filter_map(|l| {
                let mut it = l.splitn(3, '|');
                let (d, s, p) = (it.next()?, it.next()?, it.next()?);
                parse_int(d)?;
                parse_long(s)?;
                (!p.is_empty()).then(|| (d.to_string(), s.to_string(), p.to_string()))
            })
            .collect()
    }

    /// The turn kept for this file, when the file still has the size it had then.
    pub fn get(f: &Path, file: &str) -> Option<i32> {
        let size = std::fs::metadata(file).map(|m| m.len() as i64).unwrap_or(-1);
        read(f).into_iter().rev().find(|(_, _, p)| same_path(p, file)).filter(|(_, s, _)| *s == size).map(|(d, _, _)| d)
    }

    /// Keeps (Some) or forgets (None) a file's turn, as 1.x's TurnMemory.Set: the size is the file's size now
    /// (-1 when it can't be read). Returns false when nothing was written.
    pub fn set(f: &Path, file: &str, degrees: Option<i32>) -> std::io::Result<bool> {
        let size = std::fs::metadata(file).map(|m| m.len() as i64).unwrap_or(-1);
        set_sized(f, file, degrees, size)
    }

    pub fn set_sized(f: &Path, file: &str, degrees: Option<i32>, size: i64) -> std::io::Result<bool> {
        let before = read_whole(f)?;
        let mut list = raw(lines_of(before.as_deref().unwrap_or_default()));
        list.retain(|(_, _, p)| !same_path(p, file));
        if degrees.is_none() && list.is_empty() && before.is_none() {
            return Ok(false);
        }
        if let Some(d) = degrees {
            list.push((d.to_string(), size.to_string(), file.to_string()));
        }
        let start = list.len().saturating_sub(ROTATIONS_KEPT);
        let bytes = lines_bytes(list[start..].iter().map(|(d, s, p)| format!("{d}|{s}|{p}")));
        if before.as_deref() == Some(&bytes[..]) {
            return Ok(false);
        }
        write(f, &bytes)?;
        Ok(true)
    }
}

// ------------------------------------------------------------------------------------------------ recent

pub mod recent {
    use super::*;

    pub fn file() -> PathBuf {
        real_folder().join("recent.txt")
    }

    /// Newest first; empty lines skipped.
    pub fn read(f: &Path) -> Vec<String> {
        read_lines(f).into_iter().filter(|l| !l.is_empty()).collect()
    }

    /// The list a change starts from: an error when the file can't be read now.
    fn to_change(f: &Path) -> std::io::Result<Vec<String>> {
        Ok(lines_of(&read_whole(f)?.unwrap_or_default()).into_iter().filter(|l| !l.is_empty()).collect())
    }

    pub fn write_list(f: &Path, list: &[String]) -> std::io::Result<bool> {
        let bytes = lines_bytes(list.iter().cloned());
        if std::fs::read(f).ok().as_deref() == Some(&bytes[..]) {
            return Ok(false);
        }
        write(f, &bytes)?;
        Ok(true)
    }

    /// A file or folder opened goes to the top (1.x's RememberRecent).
    pub fn remember(f: &Path, path: &str) -> std::io::Result<bool> {
        if path.is_empty() {
            return Ok(false);
        }
        let mut list = to_change(f)?;
        list.retain(|p| !same_path(p, path));
        list.insert(0, path.to_string());
        list.truncate(RECENT_KEPT);
        write_list(f, &list)
    }

    /// One taken off the list (2.0's "Remove from list"; 1.x has only Clear).
    pub fn forget(f: &Path, path: &str) -> std::io::Result<bool> {
        let mut list = to_change(f)?;
        let n = list.len();
        list.retain(|p| !same_path(p, path));
        if list.len() == n {
            return Ok(false);
        }
        write_list(f, &list)
    }

    /// Clear recent: 1.x writes an empty file.
    pub fn clear(f: &Path) -> std::io::Result<bool> {
        if !f.exists() {
            return Ok(false);
        }
        write_list(f, &[])
    }
}

// ------------------------------------------------------------------------------------------------ a 2.0 beta's lists

/// What a 2.0 beta kept in its own lists (%APPDATA%\FastViewer2\...) and 1.x's lists don't have yet goes into 1.x's
/// lists, once (when the settings store took the beta's settings in). 1.x's own lines stay exactly as they are; a
/// beta line is only added for a file 1.x's list doesn't have. Returns a line per list for the log.
pub fn take_in_beta(beta_dir: &Path, v1_dir: &Path) -> Vec<String> {
    let mut log = Vec::new();
    // positions: the beta's are appended (most recent) for files 1.x has no place for
    let (bf, vf) = (beta_dir.join("positions.txt"), v1_dir.join("positions.txt"));
    if bf.exists() && read_whole(&vf).is_ok() {
        let have = positions::read(&vf);
        let add: Vec<(String, Option<f64>)> =
            positions::read(&bf).into_iter().filter(|(_, p)| !have.iter().any(|(_, h)| same_path(h, p))).map(|(s, p)| (p, Some(s))).collect();
        let n = add.len();
        match positions::apply(&vf, &add) {
            Ok(_) => log.push(format!("positions: {n} taken in from the beta")),
            Err(e) => log.push(format!("positions: couldn't write {}: {e}", vf.display())),
        }
    }
    // rotations: the same
    let (bf, vf) = (beta_dir.join("rotations.txt"), v1_dir.join("rotations.txt"));
    if bf.exists() && read_whole(&vf).is_ok() {
        let have = rotations::read(&vf);
        let mut n = 0;
        for (d, s, p) in rotations::read(&bf) {
            if have.iter().any(|(_, _, h)| same_path(h, &p)) {
                continue;
            }
            if let Err(e) = rotations::set_sized(&vf, &p, Some(d), s) {
                log.push(format!("rotations: couldn't write {}: {e}", vf.display()));
                break;
            }
            n += 1;
        }
        log.push(format!("rotations: {n} taken in from the beta"));
    }
    // recent: 1.x's list first (its order kept), then the beta's files it doesn't have, 20 at most
    let (bf, vf) = (beta_dir.join("recent.txt"), v1_dir.join("recent.txt"));
    if bf.exists() {
        let mut list = match read_whole(&vf) {
            Ok(b) => lines_of(&b.unwrap_or_default()).into_iter().filter(|l| !l.is_empty()).collect::<Vec<_>>(),
            Err(e) => {
                log.push(format!("recent: couldn't read {}: {e}", vf.display()));
                return log;
            }
        };
        let n0 = list.len();
        for p in recent::read(&bf) {
            if list.len() >= RECENT_KEPT {
                break;
            }
            if !list.iter().any(|h| same_path(h, &p)) {
                list.push(p);
            }
        }
        let n = list.len() - n0;
        if n > 0 {
            match recent::write_list(&vf, &list) {
                Ok(_) => log.push(format!("recent: {n} taken in from the beta")),
                Err(e) => log.push(format!("recent: couldn't write {}: {e}", vf.display())),
            }
        } else {
            log.push("recent: nothing new in the beta's list".into());
        }
    }
    log
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("fvmigrate-lists-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn ignore_case_like_dotnet() {
        assert!(same_path(r"C:\Users\Ä.mp4", r"c:\users\ä.MP4"));
        assert!(!same_path(r"C:\a.mp4", r"C:\b.mp4"));
        assert!(!same_path("straße", "STRASSE"));
    }

    #[test]
    fn positions_like_1x() {
        let d = scratch("pos");
        let f = d.join("positions.txt");
        std::fs::write(&f, "12.3|C:\\a.mp4\r\nbad line\r\n|C:\\x.mp4\r\n99.0|C:\\b.mp4\r\n").unwrap();
        assert_eq!(read_lines(&f).len(), 4);
        assert_eq!(positions::read(&f).len(), 2);
        assert_eq!(positions::get(&f, "c:\\A.MP4"), Some(12.3));
        // a change: 1.x drops the lines it can't read and puts the changed file last
        assert!(positions::set(&f, "C:\\A.mp4", Some(70.25)).unwrap());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "99.0|C:\\b.mp4\r\n70.3|C:\\A.mp4\r\n");
        // the same again: nothing written
        assert!(!positions::set(&f, "C:\\A.mp4", Some(70.26)).unwrap());
        assert!(positions::set(&f, "C:\\b.mp4", None).unwrap());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "70.3|C:\\A.mp4\r\n");
        // forgetting in a list that doesn't exist writes nothing
        assert!(!positions::set(&d.join("none.txt"), "C:\\x", None).unwrap());
        assert!(!d.join("none.txt").exists());
        // 300 kept
        let many: Vec<(String, Option<f64>)> = (0..310).map(|i| (format!("C:\\v{i}.mp4"), Some(i as f64))).collect();
        positions::apply(&f, &many).unwrap();
        let l = positions::read(&f);
        assert_eq!(l.len(), 300);
        assert_eq!(l[0].1, "C:\\v10.mp4");
    }

    #[test]
    fn rotations_like_1x() {
        let d = scratch("rot");
        let f = d.join("rotations.txt");
        let pic = d.join("pic.jpg");
        std::fs::write(&pic, b"12345").unwrap();
        let p = pic.to_string_lossy().to_string();
        assert!(!rotations::set(&f, &p, None).unwrap());
        assert!(!f.exists());
        assert!(rotations::set(&f, &p, Some(90)).unwrap());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), format!("90|5|{p}\r\n"));
        assert_eq!(rotations::get(&f, &p.to_uppercase()), Some(90));
        std::fs::write(&pic, b"123456").unwrap(); // another file under the same name: no turn
        assert_eq!(rotations::get(&f, &p), None);
        assert!(rotations::set(&f, &p, None).unwrap());
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "");
        assert!(!rotations::set(&f, &p, None).unwrap());
    }

    #[test]
    fn recent_like_1x() {
        let d = scratch("rec");
        let f = d.join("recent.txt");
        for i in 0..25 {
            recent::remember(&f, &format!("C:\\f{i}.jpg")).unwrap();
        }
        let l = recent::read(&f);
        assert_eq!(l.len(), 20);
        assert_eq!(l[0], "C:\\f24.jpg");
        // the same file in other capitals: 1.x keeps the newest spelling at the top
        assert!(recent::remember(&f, "c:\\F24.JPG").unwrap());
        assert_eq!(recent::read(&f)[0], "c:\\F24.JPG");
        assert_eq!(recent::read(&f).len(), 20);
        let bytes = std::fs::read(&f).unwrap();
        assert!(!bytes.starts_with(&[0xEF, 0xBB, 0xBF]));
        assert!(recent::forget(&f, "C:\\f23.jpg").unwrap());
        assert!(!recent::forget(&f, "C:\\f23.jpg").unwrap());
        assert!(recent::clear(&f).unwrap());
        assert_eq!(std::fs::read(&f).unwrap(), b"");
    }

    #[test]
    fn beta_lists_added_once_without_touching_1x_lines() {
        let d = scratch("beta");
        let (b, v) = (d.join("FastViewer2"), d.join("FastViewer"));
        std::fs::create_dir_all(&b).unwrap();
        std::fs::create_dir_all(&v).unwrap();
        std::fs::write(v.join("positions.txt"), "80.0|C:\\a.mp4\r\n").unwrap();
        std::fs::write(b.join("positions.txt"), "81.123|C:\\A.mp4\r\n90.5|C:\\new.mp4\r\n").unwrap();
        std::fs::write(v.join("recent.txt"), "C:\\one\r\n").unwrap();
        std::fs::write(b.join("recent.txt"), "C:\\two\r\nC:\\ONE\r\n").unwrap();
        take_in_beta(&b, &v);
        assert_eq!(std::fs::read_to_string(v.join("positions.txt")).unwrap(), "80.0|C:\\a.mp4\r\n90.5|C:\\new.mp4\r\n");
        assert_eq!(std::fs::read_to_string(v.join("recent.txt")).unwrap(), "C:\\one\r\nC:\\two\r\n");
        // a second time changes nothing
        let before = std::fs::read(v.join("positions.txt")).unwrap();
        take_in_beta(&b, &v);
        assert_eq!(std::fs::read(v.join("positions.txt")).unwrap(), before);
    }
}

#[cfg(test)]
mod review {
    use super::*;
    #[test]
    fn rotations_lines_kept_as_written() {
        let d = std::env::temp_dir().join(format!("fvmigrate-rotraw-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("rotations.txt");
        std::fs::write(&f, "+90| 12|C:/a.jpg\r\n").unwrap();
        rotations::set_sized(&f, "C:/b.jpg", Some(180), 5).unwrap();
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "+90| 12|C:/a.jpg\r\n180|5|C:/b.jpg\r\n");
    }

    fn hold(p: &Path, ms: u64) -> std::thread::JoinHandle<()> {
        use std::os::windows::fs::OpenOptionsExt;
        let f = std::fs::OpenOptions::new().read(true).share_mode(0).open(p).unwrap();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(ms));
            drop(f);
        })
    }

    /// Another program holds the lists for good: every change says so and the lists stay as they were.
    #[test]
    fn a_held_list_is_never_written_over() {
        let d = std::env::temp_dir().join(format!("fvmigrate-held-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let (a, b, r) = (d.join("positions.txt"), d.join("rotations.txt"), d.join("recent.txt"));
        std::fs::write(&a, "9.0|C:/a.mp4\r\n").unwrap();
        std::fs::write(&b, "90|1|C:/a.jpg\r\n").unwrap();
        std::fs::write(&r, "C:/a.jpg\r\n").unwrap();
        let h = [hold(&a, 2500), hold(&b, 2500), hold(&r, 2500)];
        assert!(positions::set(&a, "C:/b.mp4", Some(5.0)).is_err());
        assert!(rotations::set_sized(&b, "C:/b.jpg", Some(90), 1).is_err());
        assert!(rotations::try_read(&b).is_err());
        assert!(recent::remember(&r, "C:/b.jpg").is_err());
        h.into_iter().for_each(|h| h.join().unwrap());
        assert_eq!(std::fs::read(&a).unwrap(), b"9.0|C:/a.mp4\r\n");
        assert_eq!(std::fs::read(&b).unwrap(), b"90|1|C:/a.jpg\r\n");
        assert_eq!(std::fs::read(&r).unwrap(), b"C:/a.jpg\r\n");
    }
}

#[cfg(test)]
mod empty_list_tests {
    /// A list emptied a while ago is read at once; it waited 80 ms each time (review of 22 Dec 2026).
    #[test]
    fn an_empty_list_takes_no_time() {
        let f = std::env::temp_dir().join(format!("fv-empty-{}.txt", std::process::id()));
        let h = std::fs::File::create(&f).unwrap();
        h.set_modified(std::time::SystemTime::now() - std::time::Duration::from_secs(60)).unwrap();
        drop(h);
        let t0 = std::time::Instant::now();
        assert_eq!(super::read_whole(&f).unwrap(), Some(Vec::new()));
        assert!(t0.elapsed().as_millis() < 30, "{:?}", t0.elapsed());
        std::fs::remove_file(&f).unwrap();
    }
}
