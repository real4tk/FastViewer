// MPEG transport streams (.ts .mts .m2ts: cameras' AVCHD, TV recordings) and program streams (.mpg .mpeg, phase 4c).
//
// Windows' reader for these doesn't start its time stamps at 0 (it takes off the first clock reference, not the first
// picture's time: an ffmpeg .ts starts at 0.77 s), reports a length that can be a second short, and its jumps land at a
// guessed place in the middle of a group of pictures, where the decoder hands out broken pictures until the next key
// frame (or nothing at all, when no key frame follows). So, for these files only:
// - `info`: the start (in Windows' times) and the true length, from the file's own time stamps (PES PTS) at its head
//   and tail, tied to Windows' times by the first picture Windows reads;
// - `Scout`: a second reader that does NOT decode. Its jumps land on time, and its samples show where the key frames
//   (H.264 IDR / HEVC IRAP) are, so a jump can start decoding from a place where the key frame before the target is
//   read, and the pictures before that key frame (broken) are left out.
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use windows::{
    Win32::{
        Media::MediaFoundation::*,
        System::Com::StructuredStorage::PROPVARIANT,
    },
    core::*,
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    /// MPEG-TS with 188-byte packets, or 192 (M2TS: a 4-byte time code before each).
    Ts(usize),
    /// MPEG program stream (.mpg / .mpeg / .vob).
    Ps,
}

/// What kind of MPEG stream the file is, by its first bytes (None: not one; MP4, MKV... go their own way).
pub fn kind(path: &Path) -> Option<Kind> {
    let mut f = std::fs::File::open(path).ok()?;
    let mut b = vec![0u8; 192 * 4];
    let n = f.read(&mut b).ok()?;
    let b = &b[..n];
    for (size, off) in [(188usize, 0usize), (192, 4)] {
        if b.len() >= off + size * 3 && (0..3).all(|k| b[off + k * size] == 0x47) {
            return Some(Kind::Ts(size));
        }
    }
    if b.len() >= 4 && b[0] == 0 && b[1] == 0 && b[2] == 1 && (b[3] == 0xBA || b[3] == 0xB3 || (0xE0..=0xEF).contains(&b[3])) {
        return Some(Kind::Ps);
    }
    None
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Info {
    /// Windows' time stamp of the file's first moment (taken off every time stamp, pictures and sound alike).
    pub base: f64,
    /// Seconds from the first moment to the end.
    pub len: f64,
}

/// (With the file's size and date: one that is still being recorded kept the length it had at first: second code review, C6)
type Stamp = Option<(u64, std::time::SystemTime)>;
static CACHE: Mutex<Option<HashMap<PathBuf, (Stamp, Option<Info>)>>> = Mutex::new(None);

/// The start and length of an MPEG stream (None: not one, or nothing could be read). Kept per file for the session
/// (the picture and the sound threads both ask).
pub fn info(path: &Path) -> Option<Info> {
    let key = path.to_path_buf();
    let stamp: Stamp = std::fs::metadata(path).ok().and_then(|m| Some((m.len(), m.modified().ok()?)));
    if let Some(v) = CACHE.lock().unwrap().get_or_insert_with(HashMap::new).get(&key).filter(|v| v.0 == stamp) {
        return v.1;
    }
    let v = kind(path).and_then(|k| read_info(path, k));
    if crate::util::flag("--video-debug") {
        crate::util::log(&format!("mpeg: {:?} {:?}", kind(path), v));
    }
    CACHE.lock().unwrap().get_or_insert_with(HashMap::new).insert(key, (stamp, v));
    v
}

/// Time stamps (90 kHz) found in a piece of the file: (stream id, PTS) in file order.
fn pts_in(buf: &[u8], k: Kind) -> Vec<(u8, i64)> {
    let mut out = Vec::new();
    match k {
        Kind::Ts(size) => {
            let off = size - 188;
            // find the packet grid: a 0x47 with two more one packet apart
            let Some(start) = (0..size.min(buf.len())).find(|&i| (0..3).all(|j| buf.get(i + j * size) == Some(&0x47))) else { return out };
            let mut i = start;
            while i + 188 <= buf.len() {
                let p = &buf[i..i + 188];
                i += size;
                let _ = off;
                if p[0] != 0x47 || p[1] & 0x40 == 0 {
                    continue; // not a payload start
                }
                let afc = (p[3] >> 4) & 3;
                let mut o = 4;
                if afc & 2 != 0 {
                    o += 1 + p[4] as usize;
                }
                if afc & 1 == 0 || o + 14 > 188 {
                    continue;
                }
                if let Some(x) = pes_pts(&p[o..]) {
                    out.push(x);
                }
            }
        }
        Kind::Ps => {
            let mut i = 0;
            while i + 14 < buf.len() {
                if buf[i] == 0 && buf[i + 1] == 0 && buf[i + 2] == 1 {
                    let sid = buf[i + 3];
                    if (0xE0..=0xEF).contains(&sid) || (0xC0..=0xDF).contains(&sid) || sid == 0xBD {
                        if let Some(x) = pes_pts(&buf[i..]) {
                            out.push(x);
                        }
                        i += 6;
                        continue;
                    }
                }
                i += 1;
            }
        }
    }
    out
}

/// A PES header's (stream id, PTS), MPEG-2 or MPEG-1 style.
fn pes_pts(b: &[u8]) -> Option<(u8, i64)> {
    if b.len() < 14 || b[0] != 0 || b[1] != 0 || b[2] != 1 {
        return None;
    }
    let sid = b[3];
    if !((0xE0..=0xEF).contains(&sid) || (0xC0..=0xDF).contains(&sid) || sid == 0xBD) {
        return None;
    }
    let ts = |p: &[u8]| -> i64 { (((p[0] as i64 >> 1) & 7) << 30) | ((p[1] as i64) << 22) | (((p[2] as i64) >> 1) << 15) | ((p[3] as i64) << 7) | ((p[4] as i64) >> 1) };
    if b[6] & 0xC0 == 0x80 {
        // MPEG-2 PES
        if b[7] & 0x80 != 0 && b.len() >= 14 {
            return Some((sid, ts(&b[9..14])));
        }
        return None;
    }
    // MPEG-1: stuffing, then an optional buffer size, then the PTS
    let mut o = 6;
    while o < b.len() && b[o] == 0xFF {
        o += 1;
    }
    if o + 1 < b.len() && b[o] & 0xC0 == 0x40 {
        o += 2;
    }
    if o + 5 <= b.len() && b[o] & 0xE0 == 0x20 {
        return Some((sid, ts(&b[o..o + 5])));
    }
    None
}

fn read_info(path: &Path, k: Kind) -> Option<Info> {
    const PIECE: u64 = 4 << 20;
    let mut f = std::fs::File::open(path).ok()?;
    let size = f.metadata().ok()?.len();
    let mut head = vec![0u8; PIECE.min(size) as usize];
    f.read_exact(&mut head).ok()?;
    let first = pts_in(&head, k);
    let tail_from = size.saturating_sub(PIECE);
    let last = if tail_from == 0 {
        first.clone()
    } else {
        let mut tail = vec![0u8; (size - tail_from) as usize];
        f.seek(SeekFrom::Start(tail_from)).ok()?;
        f.read_exact(&mut tail).ok()?;
        pts_in(&tail, k)
    };
    let is_video = |s: u8| (0xE0..=0xEF).contains(&s);
    let v0 = first.iter().find(|x| is_video(x.0)).map(|x| x.1)?;
    let start = first.iter().map(|x| x.1).filter(|p| (p - v0).abs() < 90000 * 10).min()?;
    // the 33-bit clock may wrap (a recording passing 26.5 hours): unwrap the tail against the start
    let unwrap = |p: i64| if p < start - (1i64 << 32) { p + (1i64 << 33) } else { p };
    let end_v = last.iter().filter(|x| is_video(x.0)).map(|x| unwrap(x.1)).max();
    let end_a = last.iter().filter(|x| !is_video(x.0)).map(|x| unwrap(x.1)).max();
    // the last picture lasts one picture (its rate isn't known here: the usual 1/30 s is close enough for a length)
    let end = match (end_v, end_a) {
        (Some(v), Some(a)) => (v + 3003).max(a + 2160),
        (Some(v), None) => v + 3003,
        (None, Some(a)) => a + 2160,
        _ => return None,
    };
    // Windows' time of the first picture ties its times to the file's
    let mf_v0 = first_video_stamp(path)?;
    let base = mf_v0 - (v0 - start) as f64 / 90000.0;
    let len = (end - start) as f64 / 90000.0;
    if !(len > 0.0 && len < 3600.0 * 48.0) {
        return None;
    }
    Some(Info { base, len })
}

/// Windows' time stamp of the first picture it reads (compressed: nothing is decoded).
fn first_video_stamp(path: &Path) -> Option<f64> {
    unsafe {
        let r = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None).ok()?;
        let v = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).ok()?;
        r.SetStreamSelection(v, true).ok()?;
        for _ in 0..64 {
            let mut flags = 0u32;
            let mut ts = 0i64;
            let mut s = None;
            r.ReadSample(v, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut s)).ok()?;
            if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                return None;
            }
            if s.is_some() {
                return Some(ts as f64 / 1e7);
            }
        }
        None
    }
}

// ------------------------------------------------------------------------------------------- jumps

#[derive(Clone, Copy, PartialEq)]
enum Codec {
    H264,
    Hevc,
}

/// A reader of the same file that doesn't decode: it finds where a jump must start.
pub struct Scout {
    r: IMFSourceReader,
    codec: Codec,
}
unsafe impl Send for Scout {}

/// Where to start decoding for a jump: seek Windows' reader to `from` (its own times), then leave out every picture
/// before `key` (broken: decoded without the pictures they refer to).
#[derive(Clone, Copy, Debug)]
pub struct Plan {
    pub from: f64,
    pub key: f64,
}

impl Scout {
    /// For an MPEG stream whose pictures are H.264 or HEVC (None otherwise: jumps go as before).
    pub fn new(path: &Path) -> Option<Scout> {
        kind(path)?;
        unsafe {
            let r = MFCreateSourceReaderFromURL(&HSTRING::from(path.as_os_str()), None).ok()?;
            let v = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
            r.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false).ok()?;
            r.SetStreamSelection(v, true).ok()?;
            let sub = r.GetNativeMediaType(v, 0).ok()?.GetGUID(&MF_MT_SUBTYPE).ok()?;
            let codec = if sub == MFVideoFormat_H264 || sub == MFVideoFormat_H264_ES {
                Codec::H264
            } else if sub == MFVideoFormat_HEVC || sub == MFVideoFormat_HEVC_ES {
                Codec::Hevc
            } else {
                return None;
            };
            Some(Scout { r, codec })
        }
    }

    fn is_key(&self, d: &[u8]) -> bool {
        let mut i = 0;
        while i + 3 < d.len() {
            if d[i] == 0 && d[i + 1] == 0 && d[i + 2] == 1 {
                let h = d[i + 3];
                let key = match self.codec {
                    Codec::H264 => h & 0x1F == 5,
                    Codec::Hevc => (16..=21).contains(&((h >> 1) & 0x3F)),
                };
                if key {
                    return true;
                }
                i += 3;
            } else {
                i += 1;
            }
        }
        false
    }

    /// Where to start for a jump to `target` (Windows' times). Starts a little before it and goes further back until a
    /// key frame at or before the target is read; at the file's start the first key frame counts.
    pub fn plan(&mut self, target: f64) -> Plan {
        let v = MF_SOURCE_READER_FIRST_VIDEO_STREAM.0 as u32;
        let mut back = 0.5f64;
        loop {
            let from = (target - back).max(0.0);
            let mut key: Option<f64> = None;
            let mut first_key: Option<f64> = None;
            unsafe {
                let pv = PROPVARIANT::from((from * 1e7) as i64);
                if self.r.SetCurrentPosition(&GUID::zeroed(), &pv).is_err() {
                    return Plan { from, key: f64::MIN };
                }
                // decode order: a key frame's own time is its place; read until the pictures pass the target
                for _ in 0..3000 {
                    let mut flags = 0u32;
                    let mut ts = 0i64;
                    let mut s = None;
                    if self.r.ReadSample(v, 0, None, Some(&mut flags), Some(&mut ts), Some(&mut s)).is_err() {
                        break;
                    }
                    if flags & MF_SOURCE_READERF_ENDOFSTREAM.0 as u32 != 0 {
                        break;
                    }
                    let Some(s) = s else { continue };
                    let t = ts as f64 / 1e7;
                    let Ok(b) = s.ConvertToContiguousBuffer() else { continue };
                    let mut p = std::ptr::null_mut();
                    let mut len = 0u32;
                    if b.Lock(&mut p, None, Some(&mut len)).is_ok() {
                        let k = self.is_key(std::slice::from_raw_parts(p, len as usize));
                        let _ = b.Unlock();
                        if k {
                            first_key.get_or_insert(t);
                            if t <= target + 0.0005 {
                                key = Some(t);
                            }
                        }
                    }
                    // past the target: nothing more to learn (at the file's start, read on to its first key frame)
                    if t > target + 1.0 && (first_key.is_some() || from > 0.0) {
                        break;
                    }
                }
            }
            if let Some(k) = key {
                return Plan { from, key: k };
            }
            if from <= 0.0 {
                // nothing before the target: the file's first key frame
                return Plan { from: 0.0, key: first_key.unwrap_or(f64::MIN) };
            }
            // (a stream without the key frames we know, e.g. TV recordings with recovery points only: after a minute
            // back, a plain jump, as before the scout, rather than seconds of reading)
            if back >= 64.0 {
                return Plan { from: target, key: f64::MIN };
            }
            back *= 2.0;
        }
    }
}
