// Replace original after a trim (1.32.1's Replace.cs, phase 4b): the safe swap and the MP4 "Media created" times.
// Pure file work, run on the job's own thread (never the window's).
//
// The swap: the original's dates and attributes are read; a second name for its data is made (a hard link
// "<file>.fvkeep": the data can't be lost whatever happens next); the original goes to the Recycle Bin under its own
// name (retried while a player lets go); two names still = the bin holds it (one = Windows deleted it for good: the
// link is renamed back); the clip takes the name; the original's exact dates and attributes are set and read back;
// the extra name goes only while the bin still holds the data. Every failure puts the original back and says so.
use std::path::{Path, PathBuf};

/// Kinds Windows reads with its MP4 reader: the clip (an MP4 inside) can take such a name.
pub const TYPES: &[&str] = &["mp4", "m4v", "mov", "3gp", "3g2"];

/// Why this file can't be replaced (None = it can). 1.x's CantReplace, word for word.
pub fn cant_replace(file: &Path) -> Option<String> {
    let ext = file.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    if !TYPES.contains(&ext.as_str()) {
        return Some(fvlang::t("replace.onlyMp4").into());
    }
    cant_swap(file, "video", fvlang::t("replace.altClip"))
}

/// Why this file can't be swapped for an edited copy with the original kept in the Recycle Bin (None = it can):
/// read-only, a network folder, a drive without a Recycle Bin or not NTFS. `noun`: "video" / "picture"; `alt`: what to
/// use instead (a sentence).
pub fn cant_swap(file: &Path, noun: &str, alt: &str) -> Option<String> {
    // (whole sentences per noun, so every language can say them its own way)
    let what = if noun == "video" { "video" } else { "picture" };
    let Ok(md) = std::fs::metadata(file) else { return Some(fvlang::tf(&format!("replace.{what}CantChange"), &[("alt", alt)])) };
    if md.permissions().readonly() {
        return Some(fvlang::tf(&format!("replace.{what}ReadOnly"), &[("alt", alt)]));
    }
    let s = file.to_string_lossy();
    if s.starts_with(r"\\") {
        return Some(fvlang::tf("replace.network", &[("alt", &alt.to_string())]));
    }
    let root: String = s.chars().take(3).collect();
    unsafe {
        use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetVolumeInformationW};
        let r = windows::core::HSTRING::from(root.as_str());
        // DRIVE_FIXED = 3
        if GetDriveTypeW(&r) != 3 && crate::util::arg("--test-bin").is_none() {
            return Some(fvlang::tf("replace.noBin", &[("alt", &alt.to_string())]));
        }
        let mut fs = [0u16; 32];
        if GetVolumeInformationW(&r, None, None, None, None, Some(&mut fs)).is_ok() {
            let name = String::from_utf16_lossy(&fs).trim_end_matches('\0').to_uppercase();
            if name != "NTFS" {
                return Some(fvlang::tf("replace.notNtfs", &[("alt", &alt.to_string())]));
            }
        }
    }
    None
}

// ---------------------------------------------------------------- "Media created" (mvhd / tkhd / mdhd times)

fn header(f: &mut std::fs::File, pos: u64, end: u64) -> Option<(u64, [u8; 4], u64)> {
    use std::io::{Read, Seek, SeekFrom};
    if pos + 8 > end {
        return None;
    }
    let mut b = [0u8; 8];
    f.seek(SeekFrom::Start(pos)).ok()?;
    f.read_exact(&mut b).ok()?;
    let mut size = u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as u64;
    let kind = [b[4], b[5], b[6], b[7]];
    let mut hdr = 8;
    if size == 1 {
        let mut l = [0u8; 8];
        f.read_exact(&mut l).ok()?;
        size = u64::from_be_bytes(l);
        hdr = 16;
    } else if size == 0 {
        size = end - pos;
    }
    if size < hdr || size > end - pos {
        return None;
    }
    Some((size, kind, hdr))
}

fn find(f: &mut std::fs::File, from: u64, end: u64, want: &[u8; 4]) -> Option<(u64, u64)> {
    let mut pos = from;
    while let Some((size, kind, hdr)) = header(f, pos, end) {
        if &kind == want {
            return Some((pos + hdr, pos + size));
        }
        pos += size;
    }
    None
}

fn read_times(f: &mut std::fs::File, at: u64) -> Option<(u64, u64)> {
    use std::io::{Read, Seek, SeekFrom};
    let mut v = [0u8; 1];
    f.seek(SeekFrom::Start(at)).ok()?;
    f.read_exact(&mut v).ok()?;
    let n = if v[0] == 1 { 8 } else { 4 };
    let mut b = [0u8; 16];
    f.seek(SeekFrom::Start(at + 4)).ok()?;
    f.read_exact(&mut b[..2 * n]).ok()?;
    let (mut c, mut m) = (0u64, 0u64);
    for i in 0..n {
        c = c << 8 | b[i] as u64;
        m = m << 8 | b[n + i] as u64;
    }
    Some((c, m))
}

fn write_times(f: &mut std::fs::File, at: u64, c: u64, m: u64) {
    use std::io::{Read, Seek, SeekFrom, Write};
    let mut v = [0u8; 1];
    if f.seek(SeekFrom::Start(at)).is_err() || f.read_exact(&mut v).is_err() {
        return;
    }
    let n = if v[0] == 1 { 8 } else { 4 };
    if n == 4 && (c > u32::MAX as u64 || m > u32::MAX as u64) {
        return;
    }
    let mut b = [0u8; 16];
    for i in 0..n {
        b[n - 1 - i] = (c >> (8 * i)) as u8;
        b[2 * n - 1 - i] = (m >> (8 * i)) as u8;
    }
    if f.seek(SeekFrom::Start(at + 4)).is_ok() {
        let _ = f.write_all(&b[..2 * n]);
    }
}

/// The movie header's creation and modification times (File Explorer's "Media created").
pub fn movie_times(file: &Path) -> Option<(u64, u64)> {
    let mut f = std::fs::File::open(file).ok()?;
    let end = f.metadata().ok()?.len();
    let (moov, moov_end) = find(&mut f, 0, end, b"moov")?;
    let (mvhd, _) = find(&mut f, moov, moov_end, b"mvhd")?;
    read_times(&mut f, mvhd)
}

/// Writes those times into a new file's movie, track and media headers (in place: fixed-size fields).
pub fn write_movie_times(file: &Path, c: u64, m: u64) {
    let Ok(mut f) = std::fs::OpenOptions::new().read(true).write(true).open(file) else { return };
    let Ok(end) = f.metadata().map(|x| x.len()) else { return };
    let Some((moov, moov_end)) = find(&mut f, 0, end, b"moov") else { return };
    if let Some((b, _)) = find(&mut f, moov, moov_end, b"mvhd") {
        write_times(&mut f, b, c, m);
    }
    let mut pos = moov;
    while let Some((size, kind, hdr)) = header(&mut f, pos, moov_end) {
        let (trak, trak_end) = (pos + hdr, pos + size);
        pos += size;
        if &kind != b"trak" {
            continue;
        }
        if let Some((b, _)) = find(&mut f, trak, trak_end, b"tkhd") {
            write_times(&mut f, b, c, m);
        }
        if let Some((mdia, mdia_end)) = find(&mut f, trak, trak_end, b"mdia") {
            if let Some((b, _)) = find(&mut f, mdia, mdia_end, b"mdhd") {
                write_times(&mut f, b, c, m);
            }
        }
    }
    let _ = f.sync_all();
}

// ---------------------------------------------------------------- the safe swap

/// Created, modified (FILETIME ticks) and attributes.
fn stamps(p: &Path) -> Option<(u64, u64, u32)> {
    use std::os::windows::fs::MetadataExt;
    let m = std::fs::metadata(p).ok()?;
    Some((m.creation_time(), m.last_write_time(), m.file_attributes()))
}

fn set_stamps(p: &Path, created: u64, modified: u64, attrs: u32) -> bool {
    use windows::Win32::Foundation::{CloseHandle, FILETIME};
    use windows::Win32::Storage::FileSystem::*;
    unsafe {
        let h = CreateFileW(&windows::core::HSTRING::from(p.as_os_str()), FILE_WRITE_ATTRIBUTES.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None);
        let Ok(h) = h else { return false };
        let ft = |t: u64| FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
        let ok = SetFileTime(h, Some(&ft(created)), None, Some(&ft(modified))).is_ok();
        let _ = CloseHandle(h);
        let _ = SetFileAttributesW(&windows::core::HSTRING::from(p.as_os_str()), FILE_FLAGS_AND_ATTRIBUTES(attrs));
        ok && stamps(p).map(|(c, m, _)| c == created && m == modified).unwrap_or(false)
    }
}

/// How many names the file's data has (2 = the link and the original / the bin's copy).
fn link_count(p: &Path) -> u32 {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::Storage::FileSystem::*;
    unsafe {
        let Ok(h) = CreateFileW(&windows::core::HSTRING::from(p.as_os_str()), 0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) else { return 0 };
        let mut i = BY_HANDLE_FILE_INFORMATION::default();
        let n = if GetFileInformationByHandle(h, &mut i).is_ok() { i.nNumberOfLinks } else { 0 };
        let _ = CloseHandle(h);
        n
    }
}

fn put_back(link: &Path, file: &Path, st: (u64, u64, u32)) -> Result<(), String> {
    for n in 0.. {
        match std::fs::rename(link, file) {
            Ok(()) => break,
            Err(_) if n < 30 => std::thread::sleep(std::time::Duration::from_millis(100)),
            Err(_) => {
                return Err(fvlang::tf("replace.keptAs", &[("link", &(link.file_name().unwrap_or_default().to_string_lossy()).to_string()), ("name", &(file.file_name().unwrap_or_default().to_string_lossy()).to_string())]));
            }
        }
    }
    let _ = set_stamps(file, st.0, st.1, st.2);
    Ok(())
}

/// Tests: `--replace-fail <stage>` (convert, check, move) makes that stage fail.
pub fn fail_at(stage: &str) -> bool {
    crate::util::arg("--replace-fail").map(|s| s == stage).unwrap_or(false)
}

/// The clip `temp` takes `file`'s place; the original goes to the Recycle Bin. Err = a sentence for the user (the
/// original is then where it was, byte for byte, with its dates). `owner` = the window (the bin's own questions).
pub fn swap(file: &Path, temp: &Path, owner: isize) -> Result<(), String> {
    let st = stamps(file).ok_or_else(|| fvlang::t("replace.cantRead").to_string())?;
    // (a name that is taken is never deleted: it may hold an original kept by an earlier failure)
    let link = (1..100).map(|n| PathBuf::from(format!("{}.fvkeep{}", file.display(), if n == 1 { String::new() } else { n.to_string() }))).find(|p| !p.exists()).ok_or_else(|| fvlang::t("replace.tooManyCopies").to_string())?;
    if let Err(e) = std::fs::hard_link(file, &link) {
        let code = e.raw_os_error().unwrap_or(0);
        if code == 32 || code == 33 {
            return Err(fvlang::t("replace.inUse").into());
        }
        return Err(fvlang::tf("replace.notSafeCode", &[("code", &code.to_string())]));
    }
    if link_count(&link) < 2 {
        let _ = std::fs::remove_file(&link);
        return Err(fvlang::t("replace.notSafe").into());
    }
    // to the bin (a player may need a moment to let go of the file)
    let owner = windows::Win32::Foundation::HWND(owner as _);
    let mut gone = false;
    for _ in 0..50 {
        let r = crate::shell::recycle(file, owner);
        if r.is_ok() && !file.exists() {
            gone = true;
            break;
        }
        if r.is_err_and(|e| e.code() == crate::shell::NO_BIN) {
            let _ = std::fs::remove_file(&link);
            return Err(fvlang::t("replace.binFailed").into());
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    if !gone {
        if file.exists() {
            let _ = std::fs::remove_file(&link);
        } else {
            let _ = std::fs::rename(&link, file);
        }
        return Err(fvlang::t("replace.inUse").into());
    }
    // two names left = one is in the bin; one = Windows deleted it for good: put back
    if link_count(&link) < 2 && crate::util::arg("--test-bin").is_none() {
        put_back(&link, file, st)?;
        return Err(fvlang::t("replace.binFailed").into());
    }
    let moved = if fail_at("move") {
        false
    } else {
        let mut ok = false;
        for _ in 0..30 {
            if std::fs::rename(temp, file).is_ok() {
                ok = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        ok
    };
    if !moved {
        put_back(&link, file, st)?;
        return Err(fvlang::t("replace.putBack").into());
    }
    // the original's exact dates: the same place in a folder sorted by date
    for _ in 0..3 {
        if set_stamps(file, st.0, st.1, st.2) {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    // the extra name goes only while the bin still holds the data under its own
    if link_count(&link) >= 2 || crate::util::arg("--test-bin").is_some() {
        let _ = std::fs::remove_file(&link);
    }
    Ok(())
}
