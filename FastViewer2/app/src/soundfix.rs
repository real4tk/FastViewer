// Sound that stops Windows from playing a file (phase 5; 1.x 1.26 SoundFix.cs, ported as it was). Windows refuses
// a whole .mp4 / .m4a when an AAC track's short description (the AudioSpecificConfig: kind of AAC, samples a second,
// channels) was left out by the tool that made it (VK downloads, written by Lavf). "Make a playable copy" copies the
// file and writes those 2 bytes in: the same descriptors written with shorter lengths leave room for them inside the
// same box, so not one byte of picture or sound moves. A file made of pieces whose header says "length 0" also gets
// its length (worked out from the pieces) in the copy. Rare AAC kinds and Opus / DTS / E-AC-3 / AC-4 / TrueHD in an
// MP4 are named, not fixed.
use std::fs::File;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const AAC_RATES: [u32; 13] = [96000, 88200, 64000, 48000, 44100, 32000, 24000, 22050, 16000, 12000, 11025, 8000, 7350];

#[derive(Clone, Debug, PartialEq)]
pub enum Cause {
    /// AAC without its description: fixable when the room is there.
    MissingConfig,
    /// AAC with a description too short to read.
    Damaged,
    /// A kind of AAC Windows 10 can't decode ("AAC Main", "xHE-AAC"...).
    RareAac(String),
    /// Another sound Windows can't play from an MP4 ("Opus", "DTS"...).
    Other(String),
}

#[derive(Clone, Debug)]
pub struct Trouble {
    pub cause: Cause,
    pub fixable: bool,
    /// (where in the file, the bytes to put there)
    pub patches: Vec<(u64, Vec<u8>)>,
}

fn be32(b: &[u8], i: usize) -> u64 {
    b.get(i..i + 4).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]) as u64).unwrap_or(0)
}

/// The boxes in `b[from..to]`: (type, body start, end), sizes checked.
fn boxes(b: &[u8], from: usize, to: usize) -> Vec<([u8; 4], usize, usize)> {
    let mut out = Vec::new();
    let mut p = from;
    while p + 8 <= to {
        let mut size = be32(b, p) as usize;
        let ty = [b[p + 4], b[p + 5], b[p + 6], b[p + 7]];
        let mut head = 8;
        if size == 1 {
            if p + 16 > to {
                break;
            }
            size = ((be32(b, p + 8) << 32) | be32(b, p + 12)) as usize;
            head = 16;
        } else if size == 0 {
            size = to - p;
        }
        // (sizes from the file: compared without adding, so a huge 64-bit size can't wrap around; phase 5 review)
        if size < head || size > to - p {
            break;
        }
        out.push((ty, p + head, p + size));
        p += size;
    }
    out
}

fn child(b: &[u8], from: usize, to: usize, ty: &[u8; 4]) -> Option<(usize, usize)> {
    boxes(b, from, to).into_iter().find(|x| &x.0 == ty).map(|x| (x.1, x.2))
}

/// The file's top-level boxes: (type, offset of the box, header size, size), read by seeking.
fn top_boxes(f: &mut File) -> Vec<([u8; 4], u64, u64, u64)> {
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let mut out = Vec::new();
    let mut p = 0u64;
    let mut h = [0u8; 16];
    while p + 8 <= len && out.len() < 100_000 {
        if f.seek(SeekFrom::Start(p)).is_err() || f.read_exact(&mut h[..8]).is_err() {
            break;
        }
        let mut size = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
        let ty = [h[4], h[5], h[6], h[7]];
        let mut head = 8;
        if size == 1 {
            if f.read_exact(&mut h[8..16]).is_err() {
                break;
            }
            size = u64::from_be_bytes([h[8], h[9], h[10], h[11], h[12], h[13], h[14], h[15]]);
            head = 16;
        } else if size == 0 {
            size = len - p;
        }
        if size < head || size > len - p {
            break;
        }
        out.push((ty, p, head, size));
        p += size;
    }
    out
}

fn read_at(f: &mut File, at: u64, n: usize) -> Option<Vec<u8>> {
    let mut v = vec![0u8; n];
    f.seek(SeekFrom::Start(at)).ok()?;
    f.read_exact(&mut v).ok()?;
    Some(v)
}

fn descriptor_length(d: &[u8], at: &mut usize) -> Option<usize> {
    let mut len = 0usize;
    for _ in 0..4 {
        let b = *d.get(*at)? as usize;
        *at += 1;
        len = (len << 7) | (b & 0x7F);
        if b & 0x80 == 0 {
            return Some(len);
        }
    }
    None
}

fn descriptor(d: &[u8], at: &mut usize, tag: u8) -> Option<usize> {
    if d.get(*at) != Some(&tag) {
        return None;
    }
    *at += 1;
    descriptor_length(d, at)
}

/// What is wrong with the sound of an MP4 / MOV / M4A (None: nothing found, or not such a file).
pub fn problem(p: &Path) -> Option<Trouble> {
    let mut f = File::open(p).ok()?;
    let top = top_boxes(&mut f);
    let (_, moov_at, head, size) = *top.iter().find(|b| &b.0 == b"moov")?;
    if size > 64 << 20 {
        return None;
    }
    let moov = read_at(&mut f, moov_at, size as usize)?;
    let mut found: Option<Cause> = None;
    let mut patches = Vec::new();
    for (ty, ts, te) in boxes(&moov, head as usize, moov.len()) {
        if &ty != b"trak" {
            continue;
        }
        let Some((ms, me)) = child(&moov, ts, te, b"mdia") else { continue };
        let soun = child(&moov, ms, me, b"hdlr").is_some_and(|(hs, _)| moov.get(hs + 8..hs + 12) == Some(b"soun"));
        if !soun {
            continue;
        }
        let Some((ns, ne)) = child(&moov, ms, me, b"minf") else { continue };
        let Some((ss, se)) = child(&moov, ns, ne, b"stbl") else { continue };
        let Some((ds, de)) = child(&moov, ss, se, b"stsd") else { continue };
        // the first sample entry (after version, flags, count)
        let Some(&(format, es, ee)) = boxes(&moov, ds + 8, de).first() else { continue };
        if ee < es + 28 {
            continue;
        }
        let head28 = &moov[es..es + 28];
        let channels = ((head28[16] as u32) << 8) | head28[17] as u32;
        let rate = ((head28[24] as u32) << 8) | head28[25] as u32;
        if &format == b"mp4a" {
            let version = ((head28[8] as u32) << 8) | head28[9] as u32;
            let inside = es + 28 + if version == 1 { 16 } else if version == 2 { 36 } else { 0 };
            let Some((xs, xe)) = child(&moov, inside.min(ee), ee, b"esds") else { continue };
            let (cause, patch) = look_at_esds(&moov[xs..xe], channels, rate);
            if let Some((off, bytes)) = patch {
                patches.push((moov_at + (xs + off) as u64, bytes));
            }
            if found.is_none() {
                found = cause;
            }
        } else if found.is_none() {
            let name = match &format {
                b"Opus" => Some("Opus"),
                b"dtsc" | b"dtsh" | b"dtsl" | b"dtse" => Some("DTS"),
                b"ec-3" => Some("Dolby Digital Plus"),
                b"ac-4" => Some("Dolby AC-4"),
                b"mlpa" => Some("Dolby TrueHD"),
                _ => None,
            };
            found = name.map(|n| Cause::Other(n.into()));
        }
    }
    let cause = found?;
    let fixable = !patches.is_empty() && cause == Cause::MissingConfig;
    if fixable {
        // such files (saved in pieces) often don't say how long they are either: the copy gets that too
        if let Some(l) = length_patch(&mut f, &top, &moov, moov_at, head as usize) {
            patches.push(l);
        }
    }
    Some(Trouble { cause, fixable, patches })
}

/// One AAC track's esds body (`d`, version + flags first): what is wrong, and for a missing AudioSpecificConfig the
/// bytes (offset in `d`, bytes) that put one in without the box growing by a single byte.
fn look_at_esds(d: &[u8], channels: u32, rate: u32) -> (Option<Cause>, Option<(usize, Vec<u8>)>) {
    let length = d.len().min(4096);
    if length < 12 {
        return (None, None);
    }
    let d = &d[..length];
    let mut at = 4;
    let Some(es_len) = descriptor(d, &mut at, 0x03) else { return (None, None) };
    let es_end = length.min(at + es_len);
    let es_head = at;
    if at + 3 > length {
        return (None, None);
    }
    let flags = d[at + 2];
    at += 3;
    if flags & 0x80 != 0 {
        at += 2;
    }
    if flags & 0x40 != 0 && at < length {
        at += 1 + d[at] as usize;
    }
    if flags & 0x20 != 0 {
        at += 2;
    }
    let es_head_len = at - es_head;
    let Some(dc_len) = descriptor(d, &mut at, 0x04) else { return (None, None) };
    if dc_len < 13 {
        return (Some(Cause::Damaged), None); // (a decoder description shorter than its fixed part: not ours to rebuild)
    }
    if at + 13 > length {
        return (None, None);
    }
    let (dc_start, dc_end) = (at, length.min(at + dc_len));
    let object = d[at];
    if object != 0x40 && object != 0x67 {
        return (None, None); // (MP3 and the like in an .mp4: Windows plays those)
    }
    at += 13;
    if at < dc_end && d[at] == 0x05 {
        let Some(info_len) = descriptor(d, &mut at, 0x05) else { return (Some(Cause::Damaged), None) };
        if info_len < 2 || at + 2 > length {
            return (Some(Cause::Damaged), None);
        }
        let mut kind = (d[at] >> 3) as u32;
        if kind == 31 {
            kind = 32 + ((((d[at] & 7) as u32) << 3) | (d[at + 1] >> 5) as u32);
        }
        let name = match kind {
            1 => Some("AAC Main"),
            3 => Some("AAC SSR"),
            4 => Some("AAC LTP"),
            23 => Some("AAC-LD"),
            39 => Some("AAC-ELD"),
            42 => Some("xHE-AAC"),
            _ => None, // AAC-LC, HE-AAC, HE-AAC v2: Windows plays these
        };
        return (name.map(|n| Cause::RareAac(n.into())), None);
    }
    // no AudioSpecificConfig: the same descriptors, written as short as they go, leave room for it
    let missing = Some(Cause::MissingConfig);
    let Some(ri) = AAC_RATES.iter().position(|&r| r == rate) else { return (missing, None) };
    if !(1..=7).contains(&channels) {
        return (missing, None);
    }
    let config = [((2 << 3) | (ri >> 1)) as u8, (((ri & 1) << 7) as u32 | (channels << 3)) as u8]; // AAC-LC
    let mut rest = Vec::new(); // what follows inside the ES descriptor (the "SL" descriptor), each written short
    let mut p = dc_end;
    while p + 2 <= es_end {
        let tag = d[p];
        let mut q = p + 1;
        let Some(len) = descriptor_length(d, &mut q) else { return (missing, None) };
        if q + len > length || len > 255 {
            return (missing, None);
        }
        rest.push(tag);
        rest.push(len as u8);
        rest.extend_from_slice(&d[q..q + len]);
        p = q + len;
    }
    let room = length - 4;
    let smallest = 2 + es_head_len + 2 + 13 + 4 + rest.len();
    if room < smallest || room - smallest > 9 {
        return (missing, None);
    }
    let spare = room - smallest; // filled by writing lengths the long way (up to 3 more bytes each)
    let pad_es = spare.min(3);
    let pad_dc = (spare - pad_es).min(3);
    let pad_info = spare - pad_es - pad_dc;
    let mut o: Vec<u8> = Vec::with_capacity(room);
    let open = |o: &mut Vec<u8>, tag: u8, len: usize, pad: usize| {
        o.push(tag);
        o.extend(std::iter::repeat_n(0x80, pad));
        o.push(len as u8);
    };
    let info_size = 2 + pad_info + 2;
    let dc_size = 13 + info_size;
    open(&mut o, 0x03, es_head_len + 2 + pad_dc + dc_size + rest.len(), pad_es);
    o.extend_from_slice(&d[es_head..es_head + es_head_len]);
    open(&mut o, 0x04, dc_size, pad_dc);
    o.extend_from_slice(&d[dc_start..dc_start + 13]);
    open(&mut o, 0x05, 2, pad_info);
    o.extend_from_slice(&config);
    o.extend_from_slice(&rest);
    if o.len() != room {
        return (missing, None);
    }
    (missing, Some((4, o)))
}

/// A file made of pieces whose header gives its length as 0: the length from the pieces (tfdt + trun of each moof),
/// as the 4 bytes for mvhd's duration. None when it has a length or none can be found.
fn length_patch(f: &mut File, top: &[([u8; 4], u64, u64, u64)], moov: &[u8], moov_at: u64, head: usize) -> Option<(u64, Vec<u8>)> {
    let (mvs, _) = child(moov, head, moov.len(), b"mvhd")?;
    if moov.get(mvs)? != &0 {
        return None; // (version 1 headers: left alone)
    }
    let movie_scale = be32(moov, mvs + 12);
    if be32(moov, mvs + 16) != 0 || movie_scale == 0 {
        return None;
    }
    let mut scale = std::collections::HashMap::new();
    let mut usual = std::collections::HashMap::new();
    for (ty, s, e) in boxes(moov, head, moov.len()) {
        if &ty == b"trak" {
            let (Some((th, _)), Some((ms, me))) = (child(moov, s, e, b"tkhd"), child(moov, s, e, b"mdia")) else { continue };
            let Some((mh, _)) = child(moov, ms, me, b"mdhd") else { continue };
            let id = if moov.get(th) == Some(&1) { be32(moov, th + 20) } else { be32(moov, th + 12) };
            let sc = if moov.get(mh) == Some(&1) { be32(moov, mh + 20) } else { be32(moov, mh + 12) };
            scale.insert(id, sc);
        } else if &ty == b"mvex" {
            for (t2, s2, _) in boxes(moov, s, e) {
                if &t2 == b"trex" {
                    usual.insert(be32(moov, s2 + 4), be32(moov, s2 + 12));
                }
            }
        }
    }
    let mut longest = 0f64;
    let mut pieces = 0;
    for &(ty, at, h, size) in top {
        if &ty != b"moof" || size > 16 << 20 {
            continue;
        }
        pieces += 1;
        let m = read_at(f, at, size as usize)?;
        for (t2, s2, e2) in boxes(&m, h as usize, m.len()) {
            if &t2 != b"traf" {
                continue;
            }
            let (mut id, mut each, mut starts, mut ticks) = (0u64, 0u64, None::<u64>, 0u64);
            for (t3, s3, e3) in boxes(&m, s2, e2) {
                match &t3 {
                    b"tfhd" => {
                        let flags = be32(&m, s3) & 0xFF_FFFF;
                        id = be32(&m, s3 + 4);
                        let at = s3 + 8 + if flags & 1 != 0 { 8 } else { 0 } + if flags & 2 != 0 { 4 } else { 0 };
                        each = usual.get(&id).copied().unwrap_or(0);
                        if flags & 8 != 0 {
                            each = be32(&m, at);
                        }
                    }
                    b"tfdt" => starts = Some(if m.get(s3) == Some(&1) { (be32(&m, s3 + 4) << 32) | be32(&m, s3 + 8) } else { be32(&m, s3 + 4) }),
                    b"trun" => {
                        let flags = be32(&m, s3) & 0xFF_FFFF;
                        let count = be32(&m, s3 + 4) as usize;
                        if flags & 0x100 == 0 {
                            ticks += count as u64 * each;
                        } else {
                            let skip = if flags & 1 != 0 { 4 } else { 0 } + if flags & 4 != 0 { 4 } else { 0 };
                            let row = 4 + if flags & 0x200 != 0 { 4 } else { 0 } + if flags & 0x400 != 0 { 4 } else { 0 } + if flags & 0x800 != 0 { 4 } else { 0 };
                            if count > 1_000_000 || s3 + 8 + skip + count * row > e3 {
                                return None;
                            }
                            for i in 0..count {
                                ticks += be32(&m, s3 + 8 + skip + i * row);
                            }
                        }
                    }
                    _ => {}
                }
            }
            if let (Some(st), Some(&ps)) = (starts, scale.get(&id)) {
                if ps > 0 {
                    longest = longest.max((st + ticks) as f64 / ps as f64);
                }
            }
        }
    }
    if pieces == 0 || longest <= 0.0 || longest * movie_scale as f64 > u32::MAX as f64 {
        return None;
    }
    let total = (longest * movie_scale as f64).round() as u32;
    Some((moov_at + (mvs + 16) as u64, total.to_be_bytes().to_vec()))
}

/// "<name> (playable).<ext>" (then "(playable 2)"...) next to the file.
pub fn copy_name(p: &Path) -> PathBuf {
    let dir = p.parent().unwrap_or(Path::new("."));
    let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let ext = p.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let mut t = dir.join(format!("{stem} (playable){ext}"));
    let mut n = 2;
    while t.exists() {
        t = dir.join(format!("{stem} (playable {n}){ext}"));
        n += 1;
    }
    t
}

/// Makes the playable copy (a worker thread's job): copies, patches, checks the copy reads back fine and Windows
/// finds its sound, keeps the original's date + 10 ms (next to it when sorted by date), then names it.
/// `progress(0..1)`; `cancel()` true stops it. Errors in plain words.
pub fn make_copy(src: &Path, progress: &dyn Fn(f64), cancel: &dyn Fn() -> bool) -> Result<PathBuf, String> {
    let t = problem(src).filter(|t| t.fixable).ok_or_else(|| fvlang::t("fix.notThisWay").to_string())?;
    let target = copy_name(src);
    let temp = PathBuf::from(format!("{}.fvfix.tmp", target.display()));
    let run = || -> Result<PathBuf, String> {
        let mut from = File::open(src).map_err(|e| e.to_string())?;
        let mut to = File::create(&temp).map_err(|e| e.to_string())?;
        let total = from.metadata().map(|m| m.len()).unwrap_or(0).max(1);
        let mut buf = vec![0u8; 1 << 20];
        let mut done = 0u64;
        loop {
            if cancel() {
                return Err(String::new());
            }
            let n = from.read(&mut buf).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            to.write_all(&buf[..n]).map_err(|e| e.to_string())?;
            done += n as u64;
            progress(0.95 * done as f64 / total as f64);
        }
        for (at, bytes) in &t.patches {
            to.seek(SeekFrom::Start(*at)).map_err(|e| e.to_string())?;
            to.write_all(bytes).map_err(|e| e.to_string())?;
        }
        to.sync_all().map_err(|e| e.to_string())?;
        drop(to);
        if cancel() {
            return Err(String::new());
        }
        // checked before it gets its name: the description reads back fine and Windows finds the sound
        // (another track's own, unfixable trouble doesn't count against this fix: only a description still missing)
        if problem(&temp).is_some_and(|t| t.cause == Cause::MissingConfig) || crate::mf::sound_stream_indexes(&temp).is_empty() {
            return Err(fvlang::t("fix.stillNot").to_string());
        }
        if let Ok(m) = std::fs::metadata(src).and_then(|m| m.modified()) {
            if let Ok(f) = File::options().write(true).open(&temp) {
                let _ = f.set_modified(m + std::time::Duration::from_millis(10));
            }
        }
        // never over a file that appeared meanwhile (rename would replace it): a free name is picked again
        let mut target = target.clone();
        if target.exists() {
            target = copy_name(src);
        }
        if target.exists() {
            return Err(fvlang::t("fix.stillNot").to_string());
        }
        std::fs::rename(&temp, &target).map_err(|e| e.to_string())?;
        progress(1.0);
        Ok(target)
    };
    let r = run();
    if r.is_err() {
        let _ = std::fs::remove_file(&temp);
    }
    r
}
