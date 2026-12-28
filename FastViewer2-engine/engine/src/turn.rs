// Saving a video's turn into the MP4 / MOV itself (port of 1.21's VideoInfo.WriteTurn and Rotations.cs): the display
// matrix in every video track's header is rewritten in place. The matrix has a fixed size, so nothing in the file
// moves: picture and sound stay byte for byte the same.
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;

fn be32(b: &[u8], i: usize) -> u32 {
    u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// The boxes of [start, end) in the file: (type, where the body starts, where the box ends).
fn boxes(f: &mut File, start: u64, end: u64) -> Vec<([u8; 4], u64, u64)> {
    let mut out = Vec::new();
    let mut at = start;
    while at + 8 <= end {
        let mut h = [0u8; 16];
        if f.seek(SeekFrom::Start(at)).is_err() || f.read_exact(&mut h[..8]).is_err() {
            break;
        }
        let mut size = be32(&h, 0) as u64;
        let t = [h[4], h[5], h[6], h[7]];
        let mut head = 8;
        if size == 1 {
            if f.read_exact(&mut h[8..16]).is_err() {
                break;
            }
            size = u64::from_be_bytes([h[8], h[9], h[10], h[11], h[12], h[13], h[14], h[15]]);
            head = 16;
        } else if size == 0 {
            size = end - at;
        }
        if size < head || size > end - at {
            break;
        }
        out.push((t, at + head, at + size));
        at += size;
    }
    out
}

fn find(f: &mut File, start: u64, end: u64, t: &[u8; 4]) -> Option<(u64, u64)> {
    boxes(f, start, end).into_iter().find(|b| &b.0 == t).map(|b| (b.1, b.2))
}

/// Where each video track's header matrix is in the file, with the track's width and height (16.16).
fn matrices(f: &mut File) -> Vec<(u64, u32, u32)> {
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut out = Vec::new();
    let Some((moov, moov_end)) = find(f, 0, len, b"moov") else { return out };
    for (t, a, b) in boxes(f, moov, moov_end) {
        if &t != b"trak" {
            continue;
        }
        let Some((mdia, mdia_end)) = find(f, a, b, b"mdia") else { continue };
        let Some((hdlr, _)) = find(f, mdia, mdia_end, b"hdlr") else { continue };
        let mut h = [0u8; 12];
        if f.seek(SeekFrom::Start(hdlr)).is_err() || f.read_exact(&mut h).is_err() || &h[8..12] != b"vide" {
            continue;
        }
        let Some((tkhd, tkhd_end)) = find(f, a, b, b"tkhd") else { continue };
        let mut v = [0u8; 1];
        if f.seek(SeekFrom::Start(tkhd)).is_err() || f.read_exact(&mut v).is_err() {
            continue;
        }
        let at = tkhd + 4 + if v[0] == 1 { 32 } else { 20 } + 16;
        if at + 44 > tkhd_end {
            continue;
        }
        let mut wh = [0u8; 8];
        if f.seek(SeekFrom::Start(at + 36)).is_err() || f.read_exact(&mut wh).is_err() {
            continue;
        }
        out.push((at, be32(&wh, 0), be32(&wh, 4)));
    }
    out
}

/// The turn the file itself asks for (clockwise degrees: 0, 90, 180, 270); None when it has no video track header.
pub fn read_turn(path: &Path) -> Option<u32> {
    let mut f = File::open(path).ok()?;
    let (at, _, _) = *matrices(&mut f).first()?;
    let mut m = [0u8; 8];
    f.seek(SeekFrom::Start(at)).ok()?;
    f.read_exact(&mut m).ok()?;
    let a = be32(&m, 0) as i32 as f64 / 65536.0;
    let b = be32(&m, 4) as i32 as f64 / 65536.0;
    let deg = b.atan2(a).to_degrees();
    Some(((((deg / 90.0).round() as i32) * 90 % 360 + 360) % 360) as u32)
}

/// Writes a clockwise turn (0, 90, 180, 270: the whole turn the video should show with) into every video track
/// of the file, in place. The layout phones use: [cos sin 0 / -sin cos 0 / x y 1], x and y moving the turned
/// picture back to the origin.
pub fn write_turn(path: &Path, turn: u32) -> Result<(), String> {
    let mut f = std::fs::OpenOptions::new().read(true).write(true).open(path).map_err(|e| crate::plain_io("The video can't be changed", &e))?;
    let ms = matrices(&mut f);
    if ms.is_empty() {
        return Err("This kind of video file can't be saved rotated".into());
    }
    let (cos, sin): (i32, i32) = match turn % 360 {
        90 => (0, 1),
        180 => (-1, 0),
        270 => (0, -1),
        _ => (1, 0),
    };
    for (at, w, h) in ms {
        let x = match turn % 360 {
            90 => h,
            180 => w,
            _ => 0,
        };
        let y = match turn % 360 {
            180 => h,
            270 => w,
            _ => 0,
        };
        let vals: [i32; 9] = [cos << 16, sin << 16, 0, -sin << 16, cos << 16, 0, x as i32, y as i32, 1 << 30];
        let mut m = Vec::with_capacity(36);
        for v in vals {
            m.extend_from_slice(&v.to_be_bytes());
        }
        f.seek(SeekFrom::Start(at)).map_err(|e| crate::plain_io("The video can't be changed", &e))?;
        f.write_all(&m).map_err(|e| crate::plain_io("The video can't be changed", &e))?;
    }
    f.sync_all().map_err(|e| crate::plain_io("The video can't be changed", &e))?;
    Ok(())
}

/// A copy of `src` at `dst` with the turn written into it, checked (same length, the turn reads back). The caller
/// then swaps it into the original's place (`swap_in`) once its players have let go of the file.
pub fn save_turn(src: &Path, dst: &Path, turn: u32) -> Result<(), String> {
    let r = (|| {
        std::fs::copy(src, dst).map_err(|e| crate::plain_io("The rotated copy can't be made", &e))?;
        write_turn(dst, turn)?;
        let (a, b) = (std::fs::metadata(src).map(|m| m.len()).unwrap_or(0), std::fs::metadata(dst).map(|m| m.len()).unwrap_or(1));
        if a != b || read_turn(dst) != Some(turn % 360) {
            return Err("The new file wasn't saved correctly, so the original wasn't changed".to_string());
        }
        Ok(())
    })();
    if r.is_err() {
        let _ = std::fs::remove_file(dst);
    }
    r
}

/// The original gets its own name back; something reading it for a moment (a virus scanner) is waited for, 5 s at most
/// (it was tried once, and a failure not told; code review, 21 Dec 2026).
pub fn put_back(old: &Path, file: &Path) -> bool {
    for _ in 0..50 {
        if std::fs::rename(old, file).is_ok() {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    false
}

/// Puts `temp` in `file`'s place with two renames (original -> backup name, temp -> original; rolled back if the
/// second fails). Creation time and attributes are kept; the date moves by 10 ms, so the file keeps its place by
/// date but Windows notices the change (its thumbnails are kept by file and date). As 1.x's SwapInFile.
pub fn swap_in(file: &Path, temp: &Path, backup_suffix: &str) -> Result<(), String> {
    use std::os::windows::fs::MetadataExt;
    let old = std::path::PathBuf::from(format!("{}{}", file.display(), backup_suffix));
    let meta = std::fs::metadata(file).map_err(|e| crate::plain_io("The original can't be read", &e))?;
    let _ = std::fs::remove_file(&old);
    let mut tries = 0;
    loop {
        match std::fs::rename(file, &old) {
            Ok(()) => break,
            // right after Windows read the file (a thumbnail), renaming can wait a few seconds
            Err(e) if tries < 50 && matches!(e.raw_os_error(), Some(5) | Some(32) | Some(33)) => {
                tries += 1;
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            Err(e) => return Err(crate::plain_io("The original is in use, so nothing was changed", &e)),
        }
    }
    if let Err(e) = std::fs::rename(temp, file) {
        if !put_back(&old, file) {
            // told by its name now: it is never lost silently
            return Err(format!("The new file couldn't take the original's place; the original is now called {}", old.file_name().unwrap_or_default().to_string_lossy()));
        }
        return Err(crate::plain_io("The new file couldn't replace the original, so the original was put back", &e));
    }
    // times and attributes (best effort)
    unsafe {
        use windows::Win32::Foundation::{CloseHandle, FILETIME};
        use windows::Win32::Storage::FileSystem::*;
        use windows::core::HSTRING;
        if let Ok(h) = CreateFileW(&HSTRING::from(file.as_os_str()), FILE_WRITE_ATTRIBUTES.0, FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, None, OPEN_EXISTING, FILE_FLAGS_AND_ATTRIBUTES(0), None) {
            let ft = |v: u64| FILETIME { dwLowDateTime: v as u32, dwHighDateTime: (v >> 32) as u32 };
            let created = ft(meta.creation_time());
            let written = ft(meta.last_write_time() + 100_000); // + 10 ms
            let _ = SetFileTime(h, Some(&created), None, Some(&written));
            let _ = CloseHandle(h);
        }
        let _ = SetFileAttributesW(&HSTRING::from(file.as_os_str()), FILE_FLAGS_AND_ATTRIBUTES(meta.file_attributes()));
    }
    // (a read-only original: its backup kept the flag; cleared so it can go)
    unsafe {
        use windows::Win32::Storage::FileSystem::*;
        use windows::core::HSTRING;
        let _ = SetFileAttributesW(&HSTRING::from(old.as_os_str()), FILE_ATTRIBUTE_NORMAL);
    }
    if std::fs::remove_file(&old).is_err() {
        // (a player still closing it: hidden until it can go)
        unsafe {
            use windows::Win32::Storage::FileSystem::*;
            use windows::core::HSTRING;
            let _ = SetFileAttributesW(&HSTRING::from(old.as_os_str()), FILE_ATTRIBUTE_HIDDEN);
        }
    }
    Ok(())
}
