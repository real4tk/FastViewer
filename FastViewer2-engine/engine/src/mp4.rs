// MP4 / MOV reader: every track with its whole sample table, so parts of a file can be copied as they are
// (no decoding) and cut exactly on a picture.
//
// Times: a sample has a decode time and a composition time in the track's own time scale ("ticks"); the track's
// edit list says which media time is shown at presentation time 0 and for how long. `Track::pts` gives the
// presentation time in seconds: (composition time - the edit's media start) / time scale + empty edits before it.
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

#[derive(Clone, Copy, Debug, Default)]
pub struct Sample {
    /// Where the sample's bytes are in the file.
    pub offset: u64,
    pub size: u32,
    /// Decode time and composition time, in ticks.
    pub dts: i64,
    pub cts: i64,
    /// Ticks until the next sample.
    pub dur: u32,
    /// A key frame (a picture that needs no other), or any sound packet.
    pub sync: bool,
    /// Which sample entry (stsd) describes it, from 1.
    pub desc: u32,
    /// How many real samples this stands for (plain PCM sound is handled a chunk at a time; else 1).
    pub n: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct Edit {
    /// Length in the movie's time scale.
    pub seg: u64,
    /// Where in the media it starts (ticks); -1 = nothing plays (a delay).
    pub media_time: i64,
}

#[derive(Clone, Debug, Default)]
pub struct Track {
    pub id: u32,
    /// "vide", "soun", ...
    pub kind: [u8; 4],
    pub timescale: u32,
    pub media_dur: u64,
    pub samples: Vec<Sample>,
    /// The sample entries, each a whole box (size, type, body).
    pub entries: Vec<Vec<u8>>,
    /// The first entry's code (avc1, hvc1, mp4a...).
    pub codec: [u8; 4],
    pub edits: Vec<Edit>,
    /// tkhd: the display matrix, width and height (16.16), volume (8.8), layer, alternate group, flags.
    pub matrix: [i32; 9],
    pub tk_width: u32,
    pub tk_height: u32,
    pub volume: u16,
    pub layer: u16,
    pub alt_group: u16,
    pub tk_flags: u32,
    /// mdhd language (packed ISO-639-2).
    pub lang: u16,
    pub handler_name: Vec<u8>,
    /// Pictures: stored size from the sample entry.
    pub width: u16,
    pub height: u16,
    /// Sound: channels and rate from the sample entry.
    pub channels: u16,
    pub rate: u32,
    /// Plain PCM handled a chunk at a time: bytes of one real sample (else 0).
    pub pcm_unit: u32,
    /// Place among the tracks of the same kind (0 = first).
    pub nth: usize,
    /// The movie's time scale (for the edits).
    pub movie_ts: u32,
    /// Transfer characteristic from the entry's colr box (16 = PQ, 18 = HLG; 0 = not said).
    pub transfer: u16,
    pub primaries: u16,
    pub colour_matrix: u16,
    pub full_range: bool,
    /// The tracks that hold this one's chapter names (QuickTime's `tref` / `chap`).
    pub chap: Vec<u32>,
}

#[derive(Clone, Debug, Default)]
pub struct Movie {
    pub timescale: u32,
    pub duration: u64,
    pub tracks: Vec<Track>,
    /// ftyp's major brand ("qt  " for QuickTime .mov).
    pub brand: [u8; 4],
    /// moov-level udta and meta boxes, whole (creation date, place, title...): copied into a clip as they are.
    pub extras: Vec<Vec<u8>>,
    pub creation: u64,
    pub modification: u64,
    /// The file is made of pieces (moof): the tables are in the pieces. Not copied from (it is re-encoded).
    pub fragmented: bool,
    pub file_len: u64,
}

pub fn be16(b: &[u8], i: usize) -> u16 {
    b.get(i..i + 2).map(|x| u16::from_be_bytes([x[0], x[1]])).unwrap_or(0)
}
pub fn be32(b: &[u8], i: usize) -> u32 {
    b.get(i..i + 4).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]])).unwrap_or(0)
}
pub fn be64(b: &[u8], i: usize) -> u64 {
    b.get(i..i + 8).map(|x| u64::from_be_bytes([x[0], x[1], x[2], x[3], x[4], x[5], x[6], x[7]])).unwrap_or(0)
}

/// Boxes inside `b`: (type, body, the whole box).
pub fn boxes(b: &[u8]) -> Vec<([u8; 4], &[u8], &[u8])> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + 8 <= b.len() {
        let mut size = be32(b, i) as u64;
        let t = [b[i + 4], b[i + 5], b[i + 6], b[i + 7]];
        let mut head = 8;
        if size == 1 {
            size = be64(b, i + 8);
            head = 16;
        } else if size == 0 {
            size = (b.len() - i) as u64;
        }
        // (compared this way round: a size near 2^64 wraps a sum and the walk never ends; code review, 21 Dec 2026)
        if size < head as u64 || size > (b.len() - i) as u64 {
            break;
        }
        out.push((t, &b[i + head..i + size as usize], &b[i..i + size as usize]));
        i += size as usize;
    }
    out
}

pub fn child<'a>(b: &'a [u8], t: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(b).into_iter().find(|(x, ..)| x == t).map(|(_, d, _)| d)
}

/// The boxes after a sample entry's fixed fields (pictures: 78 bytes of body, sound: 28, more for QuickTime's
/// version 1 / 2 sound entries).
pub fn entry_children(entry: &[u8], kind: &[u8; 4]) -> Option<usize> {
    if entry.len() < 16 {
        return None;
    }
    if kind == b"vide" {
        return Some(8 + 78);
    }
    if kind == b"soun" {
        // QuickTime sound entries: version 1 adds 16 bytes, version 2 is 72 bytes in all
        let version = be16(entry, 16);
        return Some(match version {
            1 => 8 + 28 + 16,
            2 => 8 + 28 + 36,
            _ => 8 + 28,
        });
    }
    None
}

/// A child box of a sample entry (avcC, hvcC, esds, colr...): its body.
pub fn entry_child<'a>(entry: &'a [u8], kind: &[u8; 4], t: &[u8; 4]) -> Option<&'a [u8]> {
    let at = entry_children(entry, kind)?;
    if at > entry.len() {
        return None;
    }
    child(&entry[at..], t)
}

/// Is this `mp4a` entry AAC? The box is used for other sound too (DTS 0xA9, Vorbis 0xDD, MP3 0x6B, AC-3 0xA5): the
/// type number in its `esds` says which (code review, 21 Dec 2026: every mp4a was called AAC).
pub fn entry_is_aac(entry: &[u8]) -> bool {
    let Some(b) = entry_child(entry, b"soun", b"esds") else { return false };
    // version and flags, then descriptors: tag, length (7 bits a byte), body
    let head = |at: usize| -> Option<(u8, usize)> {
        let tag = *b.get(at)?;
        let mut i = at + 1;
        for _ in 0..4 {
            let v = *b.get(i)?;
            i += 1;
            if v & 0x80 == 0 {
                break;
            }
        }
        Some((tag, i))
    };
    (|| -> Option<bool> {
        let (tag, at) = head(4)?;
        if tag != 3 {
            return None;
        }
        // ES_ID (2), flags (1) and what they announce
        let flags = *b.get(at + 2)?;
        let mut i = at + 3;
        if flags & 0x80 != 0 {
            i += 2;
        }
        if flags & 0x40 != 0 {
            i += 1 + *b.get(i)? as usize;
        }
        if flags & 0x20 != 0 {
            i += 2;
        }
        let (tag, at) = head(i)?;
        if tag != 4 {
            return None;
        }
        // 0x40 MPEG-4 AAC, 0x66-0x68 MPEG-2 AAC
        Some(matches!(*b.get(at)?, 0x40 | 0x66..=0x68))
    })()
    .unwrap_or(false)
}

impl Track {
    pub fn is_video(&self) -> bool {
        &self.kind == b"vide"
    }
    pub fn is_sound(&self) -> bool {
        &self.kind == b"soun"
    }
    /// The first edit that plays media: (media start in ticks, length in seconds or None = to the end).
    pub fn edit(&self) -> (i64, Option<f64>) {
        for e in &self.edits {
            if e.media_time >= 0 {
                return (e.media_time, if e.seg > 0 { Some(e.seg as f64 / self.movie_ts.max(1) as f64) } else { None });
            }
        }
        (0, None)
    }
    /// Seconds of empty edits before the media starts.
    pub fn delay(&self) -> f64 {
        let mut d = 0.0;
        for e in &self.edits {
            if e.media_time >= 0 {
                break;
            }
            d += e.seg as f64 / self.movie_ts.max(1) as f64;
        }
        d
    }
    pub fn edit_start(&self) -> f64 {
        self.edit().0 as f64 / self.timescale.max(1) as f64
    }
    /// Presentation time (seconds) of a composition time in ticks.
    pub fn pts_of(&self, cts: i64) -> f64 {
        (cts - self.edit().0) as f64 / self.timescale.max(1) as f64 + self.delay()
    }
    pub fn pts(&self, i: usize) -> f64 {
        self.pts_of(self.samples[i].cts)
    }
    /// The media time (ticks, may be between samples) shown at a presentation time.
    pub fn media_at(&self, secs: f64) -> f64 {
        (secs - self.delay()) * self.timescale as f64 + self.edit().0 as f64
    }
    /// Seconds to take off Media Foundation's time stamps of this track: Windows 10's MP4 source stamps a sample
    /// with its composition time PLUS the edit's media start (measured in FastViewer 2.0's player and in 1.x), but
    /// ONLY when the edit list does not start with an empty edit; with one, Windows' stamps are already true
    /// (FastViewer2-captions tests\edits_test.py: late.mp4 / late_lead.mp4 / pic_late.mp4).
    pub fn mf_shift(&self) -> f64 {
        if self.delay() > 0.0 { 0.0 } else { 2.0 * self.edit_start() }
    }
    /// How long the track plays (seconds): its edit, else its media from the edit's start.
    pub fn span(&self) -> f64 {
        let (start, len) = self.edit();
        match len {
            Some(l) => l + self.delay(),
            None => {
                let end = self.samples.iter().map(|s| s.cts + s.dur as i64).max().unwrap_or(0);
                (end - start).max(0) as f64 / self.timescale.max(1) as f64 + self.delay()
            }
        }
    }
    /// The most common picture length -> pictures a second (0 = unknown).
    pub fn fps(&self) -> f64 {
        if self.samples.len() < 2 {
            return 0.0;
        }
        let mut durs: Vec<u32> = self.samples.iter().take(2000).map(|s| s.dur).filter(|d| *d > 0).collect();
        if durs.is_empty() {
            return 0.0;
        }
        durs.sort_unstable();
        self.timescale as f64 / durs[durs.len() / 2] as f64
    }
    /// Clockwise degrees (0 / 90 / 180 / 270) from the display matrix.
    pub fn rotation(&self) -> u32 {
        let a = self.matrix[0] as f64 / 65536.0;
        let b = self.matrix[1] as f64 / 65536.0;
        let deg = b.atan2(a).to_degrees();
        ((((deg / 90.0).round() as i32) * 90 % 360 + 360) % 360) as u32
    }
    /// Pictures stored out of order (B-frames): composition offsets differ between samples.
    pub fn reordered(&self) -> bool {
        let mut first = None;
        for s in &self.samples {
            let o = s.cts - s.dts;
            match first {
                None => first = Some(o),
                Some(f) if f != o => return true,
                _ => {}
            }
        }
        false
    }
    pub fn bytes(&self) -> u64 {
        self.samples.iter().map(|s| s.size as u64).sum()
    }
    pub fn codec_str(&self) -> String {
        String::from_utf8_lossy(&self.codec).to_string()
    }
}

impl Movie {
    pub fn video(&self) -> Option<&Track> {
        self.tracks.iter().find(|t| t.is_video() && !t.samples.is_empty())
    }
    pub fn sounds(&self) -> Vec<&Track> {
        self.tracks.iter().filter(|t| t.is_sound() && !t.samples.is_empty()).collect()
    }
    /// How long the movie plays (seconds).
    pub fn seconds(&self) -> f64 {
        let v = self.video().map(|t| t.span()).unwrap_or(0.0);
        let s = self.sounds().iter().map(|t| t.span()).fold(0.0f64, f64::max);
        if v > 0.0 { v.max(s.min(v + 0.25)) } else { s }
    }
}

/// Is this file an MP4 / MOV inside (whatever it is called)?
pub fn looks_like_mp4(p: &Path) -> bool {
    let Ok(mut f) = File::open(p) else { return false };
    let mut h = [0u8; 12];
    if f.read_exact(&mut h).is_err() {
        return false;
    }
    matches!(&h[4..8], b"ftyp" | b"moov" | b"mdat" | b"free" | b"wide" | b"skip" | b"styp")
}

/// Reads the file's tracks. Err: not an MP4/MOV, or damaged (the reason in plain words).
pub fn open(p: &Path) -> Result<Movie, String> {
    let mut f = File::open(p).map_err(|e| format!("the file can't be opened ({e})"))?;
    let len = f.metadata().map_err(|e| e.to_string())?.len();
    let mut mv = Movie { file_len: len, ..Default::default() };
    let mut at = 0u64;
    let mut moov: Option<Vec<u8>> = None;
    while at + 8 <= len {
        f.seek(SeekFrom::Start(at)).map_err(|e| e.to_string())?;
        let mut h = [0u8; 16];
        f.read_exact(&mut h[..8]).map_err(|e| e.to_string())?;
        let mut size = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
        let t = [h[4], h[5], h[6], h[7]];
        let mut head = 8u64;
        if size == 1 {
            f.read_exact(&mut h[8..16]).map_err(|e| e.to_string())?;
            size = u64::from_be_bytes([h[8], h[9], h[10], h[11], h[12], h[13], h[14], h[15]]);
            head = 16;
        } else if size == 0 {
            size = len - at;
        }
        if size < head {
            break;
        }
        match &t {
            b"ftyp" => {
                let mut b = [0u8; 4];
                if f.read_exact(&mut b).is_ok() {
                    mv.brand = b;
                }
            }
            b"moov" => {
                if size > 512 << 20 || size > len - at {
                    return Err("the file's index is damaged".into());
                }
                let mut b = vec![0u8; (size - head) as usize];
                f.read_exact(&mut b).map_err(|_| "the file is cut short (its index is incomplete)".to_string())?;
                moov = Some(b);
            }
            b"moof" => mv.fragmented = true,
            _ => {}
        }
        // (a cut-off file's last box goes past the end; a damaged one's size may be anything up to 2^64)
        at = at.saturating_add(size);
        if moov.is_some() && mv.fragmented {
            break;
        }
    }
    let moov = moov.ok_or_else(|| "this isn't an MP4 or MOV file (or it was never finished: it has no index)".to_string())?;
    let mvhd = child(&moov, b"mvhd").ok_or("the file's index is damaged")?;
    if mvhd.first() == Some(&1) {
        mv.creation = be64(mvhd, 4);
        mv.modification = be64(mvhd, 12);
        mv.timescale = be32(mvhd, 20).max(1);
        mv.duration = be64(mvhd, 24);
    } else {
        mv.creation = be32(mvhd, 4) as u64;
        mv.modification = be32(mvhd, 8) as u64;
        mv.timescale = be32(mvhd, 12).max(1);
        mv.duration = be32(mvhd, 16) as u64;
    }
    if child(&moov, b"mvex").is_some() {
        mv.fragmented = true;
    }
    for (t, body, whole) in boxes(&moov) {
        match &t {
            b"trak" => {
                if let Some(mut tr) = read_trak(body, len)? {
                    tr.movie_ts = mv.timescale;
                    tr.nth = mv.tracks.iter().filter(|x| x.kind == tr.kind).count();
                    // (the tracks' tables may all point at the same bytes: a limit for all of them together)
                    if mv.tracks.iter().map(|x| x.samples.len()).sum::<usize>() + tr.samples.len() > 40_000_000 {
                        return Err("the file's index is damaged (too many samples)".into());
                    }
                    mv.tracks.push(tr);
                }
            }
            b"udta" | b"meta" => mv.extras.push(whole.to_vec()),
            _ => {}
        }
    }
    Ok(mv)
}

fn read_trak(trak: &[u8], file_len: u64) -> Result<Option<Track>, String> {
    let mut tr = Track::default();
    tr.matrix = [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000];
    if let Some(tkhd) = child(trak, b"tkhd") {
        let v1 = tkhd.first() == Some(&1);
        tr.tk_flags = be32(tkhd, 0) & 0xFF_FFFF;
        tr.id = if v1 { be32(tkhd, 20) } else { be32(tkhd, 12) };
        let m = 4 + if v1 { 32 } else { 20 };
        // reserved(8) layer(2) alternate group(2) volume(2) reserved(2) matrix(36) width(4) height(4)
        tr.layer = be16(tkhd, m + 8);
        tr.alt_group = be16(tkhd, m + 10);
        tr.volume = be16(tkhd, m + 12);
        for k in 0..9 {
            tr.matrix[k] = be32(tkhd, m + 16 + k * 4) as i32;
        }
        tr.tk_width = be32(tkhd, m + 52);
        tr.tk_height = be32(tkhd, m + 56);
    }
    if let Some(c) = child(trak, b"tref").and_then(|r| child(r, b"chap")) {
        tr.chap = c.chunks_exact(4).map(|x| be32(x, 0)).collect();
    }
    let Some(mdia) = child(trak, b"mdia") else { return Ok(None) };
    if let Some(mdhd) = child(mdia, b"mdhd") {
        if mdhd.first() == Some(&1) {
            tr.timescale = be32(mdhd, 20).max(1);
            tr.media_dur = be64(mdhd, 24);
            tr.lang = be16(mdhd, 32);
        } else {
            tr.timescale = be32(mdhd, 12).max(1);
            tr.media_dur = be32(mdhd, 16) as u64;
            tr.lang = be16(mdhd, 20);
        }
    }
    if let Some(hdlr) = child(mdia, b"hdlr") {
        if hdlr.len() >= 12 {
            tr.kind = [hdlr[8], hdlr[9], hdlr[10], hdlr[11]];
        }
        if hdlr.len() > 24 {
            tr.handler_name = hdlr[24..].to_vec();
        }
    }
    if let Some(elst) = child(trak, b"edts").and_then(|e| child(e, b"elst")) {
        let v1 = elst.first() == Some(&1);
        let n = be32(elst, 4) as usize;
        let mut i = 8;
        for _ in 0..n.min(256) {
            let (seg, mt) = if v1 { (be64(elst, i), be64(elst, i + 8) as i64) } else { (be32(elst, i) as u64, be32(elst, i + 4) as i32 as i64) };
            i += if v1 { 20 } else { 12 };
            tr.edits.push(Edit { seg, media_time: mt });
        }
    }
    let Some(stbl) = child(mdia, b"minf").and_then(|m| child(m, b"stbl")) else { return Ok(Some(tr)) };
    if let Some(stsd) = child(stbl, b"stsd") {
        if stsd.len() >= 8 {
            for (t, _, whole) in boxes(&stsd[8..]) {
                if tr.entries.is_empty() {
                    tr.codec = t;
                }
                tr.entries.push(whole.to_vec());
            }
        }
        if let Some(e) = tr.entries.first() {
            if tr.is_video() && e.len() >= 36 {
                tr.width = be16(e, 32);
                tr.height = be16(e, 34);
                if let Some(colr) = entry_child(e, b"vide", b"colr") {
                    if colr.len() >= 10 && (&colr[0..4] == b"nclx" || &colr[0..4] == b"nclc") {
                        tr.primaries = be16(colr, 4);
                        tr.transfer = be16(colr, 6);
                        tr.colour_matrix = be16(colr, 8);
                        tr.full_range = &colr[0..4] == b"nclx" && colr.get(10).map(|b| b & 0x80 != 0).unwrap_or(false);
                    }
                }
            }
            if tr.is_sound() && e.len() >= 36 {
                tr.channels = be16(e, 24);
                tr.rate = be32(e, 32) >> 16;
            }
        }
    }
    // --- the sample table ---
    let stsz = child(stbl, b"stsz");
    let stz2 = child(stbl, b"stz2");
    let (fixed, count) = match (stsz, stz2) {
        (Some(s), _) => (be32(s, 4), be32(s, 8) as usize),
        (None, Some(s)) => (0, be32(s, 8) as usize),
        _ => (0, 0),
    };
    // Every count is held against the table it stands for (a damaged file of 5 KB said "80 million samples": gigabytes
    // reserved for each track until Windows refused and the program ended; others ran for minutes: second code review,
    // C1, C8, N4).
    let count = count.min(match (stsz, stz2) {
        (Some(_), _) if fixed > 0 => (file_len / fixed as u64).min(usize::MAX as u64) as usize,
        (Some(s), _) => s.len().saturating_sub(12) / 4,
        (None, Some(s)) => s.len().saturating_sub(12) * 8 / (s.get(7).copied().unwrap_or(0).clamp(4, 16) as usize),
        _ => 0,
    });
    let rows = |said: usize, table: &[u8], one: usize| said.min(table.len().saturating_sub(8) / one);
    if count == 0 {
        return Ok(Some(tr));
    }
    if count > 80_000_000 {
        return Err("the file's index is damaged (too many samples)".into());
    }
    let stts = child(stbl, b"stts").unwrap_or(&[]);
    let stsc = child(stbl, b"stsc").unwrap_or(&[]);
    let stco = child(stbl, b"stco");
    let co64 = child(stbl, b"co64");
    let chunk_off = |k: usize| -> u64 {
        match (stco, co64) {
            (Some(s), _) => be32(s, 8 + k * 4) as u64,
            (None, Some(s)) => be64(s, 8 + k * 8),
            _ => 0,
        }
    };
    let chunks = match (stco, co64) {
        (Some(s), _) => rows(be32(s, 4) as usize, s, 4),
        (None, Some(s)) => rows(be32(s, 4) as usize, s, 8),
        _ => 0,
    };
    // samples per chunk and sample entry, per run of chunks
    let nsc = rows(be32(stsc, 4) as usize, stsc, 12);
    let sc = |k: usize| (be32(stsc, 8 + k * 12) as usize, be32(stsc, 12 + k * 12) as usize, be32(stsc, 16 + k * 12));
    let ntt = rows(be32(stts, 4) as usize, stts, 8);

    // Plain PCM (every sample one size, one length): a chunk at a time, or an hour of sound is 170 million samples.
    let pcm = tr.is_sound() && fixed > 0 && fixed <= 64 && ntt == 1 && count > 4096;
    if pcm {
        tr.pcm_unit = fixed;
        let delta = be32(stts, 12).max(1);
        let mut dts = 0i64;
        let mut done = 0usize;
        for r in 0..nsc {
            let (first, per, desc) = sc(r);
            let next = if r + 1 < nsc { sc(r + 1).0 } else { chunks + 1 };
            for c in first.max(1)..next.min(chunks + 1) {
                let n = per.min(count - done);
                if n == 0 {
                    break;
                }
                let off = chunk_off(c - 1);
                if off + n as u64 * fixed as u64 > file_len {
                    break; // cut short: what is there
                }
                tr.samples.push(Sample { offset: off, size: n as u32 * fixed, dts, cts: dts, dur: n as u32 * delta, sync: true, desc, n: n as u32 });
                dts += n as i64 * delta as i64;
                done += n;
            }
        }
        return Ok(Some(tr));
    }

    let size_of = |k: usize| -> u32 {
        if fixed > 0 {
            return fixed;
        }
        match (stsz, stz2) {
            (Some(s), _) => be32(s, 12 + k * 4),
            (None, Some(s)) => match s.get(7).copied().unwrap_or(0) {
                16 => be16(s, 12 + k * 2) as u32,
                8 => s.get(12 + k).copied().unwrap_or(0) as u32,
                _ => {
                    let b = s.get(12 + k / 2).copied().unwrap_or(0);
                    (if k % 2 == 0 { b >> 4 } else { b & 15 }) as u32
                }
            },
            _ => 0,
        }
    };
    if count > 20_000_000 || tr.samples.try_reserve(count).is_err() {
        return Err("the file's index is damaged (too many samples)".into());
    }
    // offsets from the chunk tables
    let mut k = 0usize;
    'chunks: for r in 0..nsc {
        let (first, per, desc) = sc(r);
        let next = if r + 1 < nsc { sc(r + 1).0 } else { chunks + 1 };
        if per == 0 {
            continue;
        }
        for c in first.max(1)..next.min(chunks + 1) {
            let mut off = chunk_off(c - 1);
            for _ in 0..per {
                if k >= count {
                    break 'chunks;
                }
                let size = size_of(k);
                tr.samples.push(Sample { offset: off, size, desc, n: 1, ..Default::default() });
                off += size as u64;
                k += 1;
            }
        }
    }
    // a file cut short (a download that never finished): only the samples that are really there
    while let Some(s) = tr.samples.last() {
        if s.offset + s.size as u64 <= file_len {
            break;
        }
        tr.samples.pop();
    }
    let n = tr.samples.len();
    // decode times
    let mut dts = 0i64;
    let mut k = 0usize;
    for e in 0..ntt {
        let (cnt, d) = (be32(stts, 8 + e * 8) as usize, be32(stts, 12 + e * 8));
        for _ in 0..cnt {
            if k >= n {
                break;
            }
            tr.samples[k].dts = dts;
            tr.samples[k].cts = dts;
            tr.samples[k].dur = d;
            dts += d as i64;
            k += 1;
        }
    }
    // composition offsets
    if let Some(ctts) = child(stbl, b"ctts") {
        let nc = rows(be32(ctts, 4) as usize, ctts, 8);
        let mut k = 0usize;
        for e in 0..nc {
            let cnt = be32(ctts, 8 + e * 8) as usize;
            let off = be32(ctts, 12 + e * 8) as i32 as i64; // (version 0 files with "negative" offsets mean it too)
            for _ in 0..cnt {
                if k >= n {
                    break;
                }
                tr.samples[k].cts = tr.samples[k].dts + off;
                k += 1;
            }
        }
    }
    // key frames
    match child(stbl, b"stss") {
        Some(stss) => {
            let ns = rows(be32(stss, 4) as usize, stss, 4);
            for e in 0..ns {
                let i = be32(stss, 8 + e * 4) as usize;
                if i >= 1 && i <= n {
                    tr.samples[i - 1].sync = true;
                }
            }
        }
        None => tr.samples.iter_mut().for_each(|s| s.sync = true),
    }
    Ok(Some(tr))
}

/// Reads a sample's bytes.
pub fn read_sample(f: &mut File, s: &Sample) -> std::io::Result<Vec<u8>> {
    let mut b = vec![0u8; s.size as usize];
    f.seek(SeekFrom::Start(s.offset))?;
    f.read_exact(&mut b)?;
    Ok(b)
}
