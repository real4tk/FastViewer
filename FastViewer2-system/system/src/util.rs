// Small shared helpers: folders, free space, moving files, random names, time.

use crate::error::SysError;
use crate::ffi::*;
use std::path::{Path, PathBuf};

/// %LOCALAPPDATA%\<name>, %APPDATA%\<name>, %TEMP%. (Inside the Claude app's MSIX sandbox some of these are
/// redirected; tests always pass their own folders.)
pub fn local_app_data() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from).unwrap_or_else(std::env::temp_dir)
}
pub fn app_data() -> PathBuf {
    std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_else(local_app_data)
}

/// Bytes the current user may still write on the volume holding `dir` (None when Windows can't tell).
pub fn free_space(dir: &Path) -> Option<u64> {
    let mut d = dir.to_path_buf();
    while !d.exists() {
        d = d.parent()?.to_path_buf();
    }
    let w = wide_os(d.as_os_str());
    let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
    if unsafe { GetDiskFreeSpaceExW(w.as_ptr(), &mut avail, &mut total, &mut free) } != 0 { Some(avail) } else { None }
}

/// Renames a file (same volume), optionally replacing the target. A running exe can be renamed this way.
pub fn move_file(from: &Path, to: &Path, replace: bool) -> Result<(), u32> {
    let a = wide_os(from.as_os_str());
    let b = wide_os(to.as_os_str());
    let flags = MOVEFILE_WRITE_THROUGH | if replace { MOVEFILE_REPLACE_EXISTING } else { 0 };
    if unsafe { MoveFileExW(a.as_ptr(), b.as_ptr(), flags) } != 0 { Ok(()) } else { Err(unsafe { GetLastError() }) }
}

pub fn move_error(what: &str, code: u32) -> SysError {
    match code {
        ERROR_ACCESS_DENIED => SysError::NoPermission(format!("{what} (Windows error 5)")),
        ERROR_SHARING_VIOLATION => SysError::InUse(format!("{what} (Windows error 32)")),
        ERROR_DISK_FULL | ERROR_HANDLE_DISK_FULL => SysError::DiskFull { place: String::new(), needed: 1, free: 0 },
        c => SysError::Io(format!("{what} (Windows error {c})")),
    }
}

/// 8 hex digits that differ every call (names of temporary files and events; not for secrets).
pub fn random_hex() -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static N: AtomicU64 = AtomicU64::new(0);
    let mut t = 0i64;
    unsafe { QueryPerformanceCounter(&mut t) };
    let mut x = (t as u64) ^ ((unsafe { GetCurrentProcessId() } as u64) << 32) ^ N.fetch_add(0x9E37_79B9, Ordering::Relaxed);
    x ^= x >> 33;
    x = x.wrapping_mul(0xff51_afd7_ed55_8ccd);
    x ^= x >> 33;
    format!("{:08x}", x as u32)
}

/// Seconds since 1970 (UTC).
pub fn now_unix() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Local wall-clock time as 1.x writes it: "2026-11-30 14:05:09".
pub fn local_stamp() -> String {
    let mut st = SYSTEMTIME::default();
    unsafe { GetLocalTime(&mut st) };
    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02}", st.wYear, st.wMonth, st.wDay, st.wHour, st.wMinute, st.wSecond)
}

/// Days since 1970-01-01 for a calendar date (proleptic Gregorian; Howard Hinnant's method).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146097 + doe - 719468
}

/// "2026-11-30 14:05:09" -> seconds since 1970 on the local clock (used only to compare stamps with each other).
pub fn stamp_seconds(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || b[10] != b' ' || b[13] != b':' || b[16] != b':' {
        return None;
    }
    let n = |a: usize, z: usize| s.get(a..z)?.parse::<i64>().ok();
    let (y, mo, d, h, mi, se) = (n(0, 4)?, n(5, 7)?, n(8, 10)?, n(11, 13)?, n(14, 16)?, n(17, 19)?);
    if !(1..=12).contains(&mo) || !(1..=31).contains(&d) || h > 23 || mi > 59 || se > 60 {
        return None;
    }
    Some(days_from_civil(y, mo as u32, d as u32) * 86400 + h * 3600 + mi * 60 + se)
}

/// Quotes one argument for a Windows command line (CommandLineToArgvW rules).
pub fn quote_arg(a: &str) -> String {
    if !a.is_empty() && !a.contains([' ', '\t', '"', '\n']) {
        return a.to_string();
    }
    let mut out = String::from("\"");
    let mut slashes = 0;
    for c in a.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.push_str(&"\\".repeat(slashes * 2 + 1));
                out.push('"');
                slashes = 0;
            }
            _ => {
                out.push_str(&"\\".repeat(slashes));
                out.push(c);
                slashes = 0;
            }
        }
    }
    out.push_str(&"\\".repeat(slashes * 2));
    out.push('"');
    out
}

/// The user's Windows user name and the PC's name (for taking them out of error reports).
pub fn user_and_pc() -> (String, String) {
    let mut ub = [0u16; 257];
    let mut un = ub.len() as u32;
    let user = if unsafe { GetUserNameW(ub.as_mut_ptr(), &mut un) } != 0 { from_wide(&ub) } else { std::env::var("USERNAME").unwrap_or_default() };
    let mut cb = [0u16; 64];
    let mut cn = cb.len() as u32;
    let pc = if unsafe { GetComputerNameW(cb.as_mut_ptr(), &mut cn) } != 0 { from_wide(&cb) } else { std::env::var("COMPUTERNAME").unwrap_or_default() };
    (user, pc)
}

/// The long form of a short (8.3) path, e.g. C:\Users\ABCDEF~1 -> C:\Users\Abc Defghij.
pub fn long_path(p: &Path) -> PathBuf {
    let w = wide_os(p.as_os_str());
    let mut buf = vec![0u16; 1024];
    let n = unsafe { GetLongPathNameW(w.as_ptr(), buf.as_mut_ptr(), buf.len() as u32) };
    if n > 0 && (n as usize) < buf.len() { PathBuf::from(from_wide(&buf)) } else { p.to_path_buf() }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn quoting() {
        assert_eq!(quote_arg("plain"), "plain");
        assert_eq!(quote_arg(r"C:\a b\c.mp4"), r#""C:\a b\c.mp4""#);
        assert_eq!(quote_arg(r"C:\a b\"), r#""C:\a b\\""#);
        assert_eq!(quote_arg(r#"say "hi""#), r#""say \"hi\"""#);
        assert_eq!(quote_arg(""), r#""""#);
    }
    #[test]
    fn stamps() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2026, 11, 30) - days_from_civil(2026, 11, 1), 29);
        let a = stamp_seconds("2026-11-30 14:05:09").unwrap();
        let b = stamp_seconds("2026-12-01 00:00:00").unwrap();
        assert_eq!(b - a, 9 * 3600 + 54 * 60 + 51);
        assert!(stamp_seconds("2026-13-01 00:00:00").is_none());
    }
}
