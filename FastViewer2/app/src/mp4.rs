// A small MP4/MOV box reader (phase 2): what Media Foundation leaves out. Its MP4 source hands out the tracks' raw
// media times and ignores the edit lists, so:
//   - AAC sound starts ~21 ms late (the encoder's priming, skipped by the edit list) and ends with padding;
//   - x264 pictures with B-frames run 2 frames late (their composition offset, skipped by the edit list);
//   - Medal clips' tracks are shifted against each other (each track's own edit).
// The player puts every sample at (raw time - edit start + empty edit) and keeps only the edit's span, so picture
// and sound line up exactly and a loop of the sound has every sample and nothing more (no gap at the seam).
// Track ids (tkhd) are matched to Media Foundation's streams by the stream identifier of its MP4 source.
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

#[derive(Clone, Debug, Default)]
pub struct Track {
    pub id: u32,
    /// "vide" / "soun" / ...
    pub kind: [u8; 4],
    pub timescale: u32,
    /// Seconds of the track's media.
    pub media_dur: f64,
    /// The first edit with media: where in the media it starts (s) and how long it lasts (s, None = to the end).
    pub edit_start: f64,
    pub edit_dur: Option<f64>,
    /// Empty edits before it (the track starts this late).
    pub edit_delay: f64,
    /// Sample entry code (avc1, hvc1, mp4a...).
    pub codec: [u8; 4],
    /// Pictures a second from stts (videos; 0 if unknown).
    pub fps: f64,
    /// The whole stts read the way 1.x's Info pane did (phase 5): the usual rate, the average, the fastest and
    /// whether the frame times vary (frames more than 1% off the usual length make up over 2%).
    pub rate: Rate,
    /// The first sample sizes (stsz, up to 64): matches Media Foundation's streams to the file's tracks.
    pub sizes: Vec<u32>,
    /// Place among the file's tracks of the same kind (0 = first).
    pub nth: usize,
    /// Pictures: the transfer from the sample entry's colr (nclx) box (16 = PQ, 18 = HLG; 0 = none). Windows 10's
    /// MP4 source reports PQ but not HLG (iPhone videos are HLG).
    pub transfer: u16,
    /// H.264 pictures: the profile from the avcC box (100 = High; 122 = 4:2:2, 244 = 4:4:4, 44 = CAVLC 4:4:4: Windows'
    /// decoder can't do those three and never says so, see mf::NOT_DECODABLE). 0 = not H.264 / unknown.
    pub avc_profile: u8,
}

#[derive(Clone, Debug, Default)]
pub struct Rate {
    pub usual: f64,
    pub avg: f64,
    pub max: f64,
    pub variable: bool,
}

impl Track {
    /// Seconds to take off Media Foundation's time stamps of this track. Measured on Windows 10 (`--probe-frames`,
    /// `--probe-sound` on clips that flash and beep exactly at 0, 2, 4 s): its MP4 source stamps every sample with
    /// its composition time PLUS the edit's media start, so the true time is the stamp minus twice that (1.x found the
    /// same "2 x" for Medal's track offsets). Pictures and sound alike.
    /// That holds only when the edit list does NOT start with an empty edit (a gap before the track begins): then
    /// Windows' stamps are already the true times, gap included, and nothing is taken off. (Until 30 Nov 2026 the
    /// gap was taken off once more: Medal clips' sound, whose tracks start with a 15 ms gap, came 15 ms late, and the
    /// pictures of ffmpeg stream-copy cuts, whose video starts with a gap, ~0.4 s late. Found by the captions chat
    /// with clips that flash and beep at known times, `FastViewer2-captions\tests\edits_test.py`; checked here with
    /// `--probe-frames`.)
    pub fn shift(&self) -> f64 {
        if self.edit_delay > 0.0 { 0.0 } else { 2.0 * self.edit_start }
    }
    /// The presentation length of this track (its edit), if known.
    pub fn span(&self) -> Option<f64> {
        self.edit_dur.map(|d| d + self.edit_delay).or(if self.media_dur > 0.0 { Some(self.media_dur - self.edit_start + self.edit_delay) } else { None })
    }
    pub fn is_sound(&self) -> bool {
        &self.kind == b"soun"
    }
    pub fn is_video(&self) -> bool {
        &self.kind == b"vide"
    }
}

static CACHE: Mutex<Option<HashMap<PathBuf, (u64, Vec<Track>)>>> = Mutex::new(None);

/// The tracks of an MP4/MOV file (empty for other files or a file it can't read). Cached by size.
pub fn tracks(p: &Path) -> Vec<Track> {
    let size = std::fs::metadata(p).map(|m| m.len()).unwrap_or(0);
    if let Some((s, t)) = CACHE.lock().unwrap().as_ref().and_then(|m| m.get(p).cloned()) {
        if s == size {
            return t;
        }
    }
    let t = read(p).unwrap_or_default();
    let mut g = CACHE.lock().unwrap();
    let m = g.get_or_insert_with(HashMap::new);
    if m.len() > 64 {
        m.clear();
    }
    m.insert(p.to_path_buf(), (size, t.clone()));
    t
}

pub fn track(p: &Path, id: u32) -> Option<Track> {
    tracks(p).into_iter().find(|t| t.id == id)
}

fn be32(b: &[u8], i: usize) -> u32 {
    b.get(i..i + 4).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]])).unwrap_or(0)
}
fn be64(b: &[u8], i: usize) -> u64 {
    b.get(i..i + 8).map(|x| u64::from_be_bytes([x[0], x[1], x[2], x[3], x[4], x[5], x[6], x[7]])).unwrap_or(0)
}

/// Boxes inside `b`: (type, body).
fn boxes(b: &[u8]) -> Vec<([u8; 4], &[u8])> {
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
        // (compared without adding: a huge 64-bit size can't wrap around)
        if size < head as u64 || size > (b.len() - i) as u64 {
            break;
        }
        out.push((t, &b[i + head..i + size as usize]));
        i += size as usize;
    }
    out
}

fn child<'a>(b: &'a [u8], t: &[u8; 4]) -> Option<&'a [u8]> {
    boxes(b).into_iter().find(|(x, _)| x == t).map(|(_, d)| d)
}

fn read(p: &Path) -> Option<Vec<Track>> {
    let ext = p.extension()?.to_string_lossy().to_ascii_lowercase();
    if !["mp4", "m4v", "mov", "3gp", "3g2", "m4a"].contains(&ext.as_str()) {
        return None;
    }
    let mut f = std::fs::File::open(p).ok()?;
    let len = f.metadata().ok()?.len();
    // find moov among the top-level boxes (it may be at the end)
    let mut at = 0u64;
    let moov = loop {
        if at + 8 > len {
            return None;
        }
        f.seek(SeekFrom::Start(at)).ok()?;
        let mut h = [0u8; 16];
        f.read_exact(&mut h[..8]).ok()?;
        let mut size = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
        let t = [h[4], h[5], h[6], h[7]];
        let mut head = 8;
        if size == 1 {
            f.read_exact(&mut h[8..16]).ok()?;
            size = u64::from_be_bytes([h[8], h[9], h[10], h[11], h[12], h[13], h[14], h[15]]);
            head = 16;
        } else if size == 0 {
            size = len - at;
        }
        if size < head || size > len - at {
            return None;
        }
        if &t == b"moov" {
            if size > 256 << 20 {
                return None;
            }
            let mut b = vec![0u8; (size - head) as usize];
            f.read_exact(&mut b).ok()?;
            break b;
        }
        at += size;
    };
    let mvhd = child(&moov, b"mvhd")?;
    let movie_ts = if mvhd.first() == Some(&1) { be32(mvhd, 20) } else { be32(mvhd, 12) }.max(1);
    let mut out = Vec::new();
    for (t, trak) in boxes(&moov) {
        if &t != b"trak" {
            continue;
        }
        let mut tr = Track::default();
        if let Some(tkhd) = child(trak, b"tkhd") {
            tr.id = if tkhd.first() == Some(&1) { be32(tkhd, 20) } else { be32(tkhd, 12) };
        }
        let Some(mdia) = child(trak, b"mdia") else { continue };
        if let Some(mdhd) = child(mdia, b"mdhd") {
            let (ts, dur) = if mdhd.first() == Some(&1) { (be32(mdhd, 20), be64(mdhd, 24)) } else { (be32(mdhd, 12), be32(mdhd, 16) as u64) };
            tr.timescale = ts.max(1);
            tr.media_dur = dur as f64 / tr.timescale as f64;
        }
        if let Some(hdlr) = child(mdia, b"hdlr") {
            if hdlr.len() >= 12 {
                tr.kind = [hdlr[8], hdlr[9], hdlr[10], hdlr[11]];
            }
        }
        if let Some(stbl) = child(mdia, b"minf").and_then(|m| child(m, b"stbl")) {
            if let Some(stsd) = child(stbl, b"stsd") {
                if stsd.len() >= 16 {
                    tr.codec = [stsd[12], stsd[13], stsd[14], stsd[15]];
                }
                // a picture's sample entry: 8 header + 8 SampleEntry + 70 VisualSampleEntry bytes, then its boxes
                if &tr.kind == b"vide" && stsd.len() > 94 {
                    let end = (8 + be32(stsd, 8) as usize).min(stsd.len());
                    if end > 94 {
                        if let Some(avcc) = child(&stsd[94..end], b"avcC") {
                            tr.avc_profile = avcc.get(1).copied().unwrap_or(0);
                        }
                        if let Some(colr) = child(&stsd[94..end], b"colr") {
                            if colr.len() >= 10 && (&colr[0..4] == b"nclx" || &colr[0..4] == b"nclc") {
                                tr.transfer = u16::from_be_bytes([colr[6], colr[7]]);
                            }
                        }
                    }
                }
            }
            if let Some(stsz) = child(stbl, b"stsz") {
                let fixed = be32(stsz, 4);
                let n = be32(stsz, 8) as usize;
                tr.sizes = if fixed > 0 { vec![fixed; n.min(64)] } else { (0..n.min(64)).map(|k| be32(stsz, 12 + k * 4)).collect() };
            }
            if let Some(stts) = child(stbl, b"stts") {
                // the most common sample length
                let n = be32(stts, 4) as usize;
                let mut best = (0u32, 0u32);
                for k in 0..n.min(10000) {
                    let (cnt, d) = (be32(stts, 8 + k * 8), be32(stts, 12 + k * 8));
                    if cnt > best.0 {
                        best = (cnt, d);
                    }
                }
                if best.1 > 0 && tr.is_video() {
                    tr.fps = tr.timescale as f64 / best.1 as f64;
                    // 1.x's VideoInfo.FrameRate: every entry (run-length, so few), the usual length = the commonest
                    let (mut frames, mut total, mut off) = (0u64, 0u64, 0u64);
                    for k in 0..n.min(200_000) {
                        let (cnt, d) = (be32(stts, 8 + k * 8) as u64, be32(stts, 12 + k * 8) as u64);
                        frames += cnt;
                        total += cnt * d;
                        if (d as f64 - best.1 as f64).abs() > best.1 as f64 * 0.01 {
                            off += cnt;
                        }
                    }
                    // the fastest: the shortest length that at least 1% of the frames have (a stray short last frame
                    // is no rate)
                    let mut shortest = best.1 as u64;
                    for k in 0..n.min(200_000) {
                        let (cnt, d) = (be32(stts, 8 + k * 8) as u64, be32(stts, 12 + k * 8) as u64);
                        if d > 0 && d < shortest && cnt * 100 >= frames.max(1) {
                            shortest = d;
                        }
                    }
                    let ts = tr.timescale as f64;
                    tr.rate = Rate {
                        usual: tr.fps,
                        avg: if total > 0 { frames as f64 * ts / total as f64 } else { tr.fps },
                        max: ts / shortest.max(1) as f64,
                        variable: off * 50 > frames,
                    };
                }
            }
        }
        if let Some(elst) = child(trak, b"edts").and_then(|e| child(e, b"elst")) {
            let v1 = elst.first() == Some(&1);
            let n = be32(elst, 4) as usize;
            let mut i = 8;
            for _ in 0..n.min(64) {
                let (seg, mt) = if v1 { (be64(elst, i), be64(elst, i + 8) as i64) } else { (be32(elst, i) as u64, be32(elst, i + 4) as i32 as i64) };
                i += if v1 { 20 } else { 12 };
                if mt == -1 {
                    tr.edit_delay += seg as f64 / movie_ts as f64;
                    continue;
                }
                tr.edit_start = mt as f64 / tr.timescale as f64;
                tr.edit_dur = if seg > 0 { Some(seg as f64 / movie_ts as f64) } else { None };
                break;
            }
        }
        tr.nth = out.iter().filter(|t: &&Track| t.kind == tr.kind).count();
        out.push(tr);
    }
    // a fragmented MP4 (browsers, screen recorders, download tools): the moov holds no samples (mdhd says 0) and the
    // length is in the moof boxes that follow. Audit item 13: no length, a dead time bar.
    if let Some(mvex) = child(&moov, b"mvex") {
        if out.iter().any(|t| t.media_dur <= 0.0) {
            fragment_lengths(&mut f, len, mvex, &mut out);
        }
    }
    Some(out)
}

/// Fills in the media length of the tracks of a fragmented MP4 from its moof boxes (tfdt + the trun samples'
/// lengths, else tfhd's / trex's default length).
fn fragment_lengths(f: &mut std::fs::File, len: u64, mvex: &[u8], out: &mut [Track]) {
    // trex: track id -> default sample length
    let mut trex: HashMap<u32, u32> = HashMap::new();
    for (t, b) in boxes(mvex) {
        if &t == b"trex" {
            trex.insert(be32(b, 4), be32(b, 12));
        }
    }
    let mut end: HashMap<u32, u64> = HashMap::new();
    let mut at = 0u64;
    let mut moofs = 0;
    while at + 8 <= len && moofs < 100_000 {
        if f.seek(SeekFrom::Start(at)).is_err() {
            break;
        }
        let mut h = [0u8; 16];
        if f.read_exact(&mut h[..8]).is_err() {
            break;
        }
        let mut size = u32::from_be_bytes([h[0], h[1], h[2], h[3]]) as u64;
        let t = [h[4], h[5], h[6], h[7]];
        let mut head = 8u64;
        if size == 1 {
            if f.read_exact(&mut h[8..16]).is_err() {
                break;
            }
            size = u64::from_be_bytes([h[8], h[9], h[10], h[11], h[12], h[13], h[14], h[15]]);
            head = 16;
        } else if size == 0 {
            size = len - at;
        }
        if size < head || size > len - at {
            break;
        }
        if &t == b"moof" && size < 16 << 20 {
            moofs += 1;
            let mut b = vec![0u8; (size - head) as usize];
            if f.read_exact(&mut b).is_err() {
                break;
            }
            for (tt, traf) in boxes(&b) {
                if &tt != b"traf" {
                    continue;
                }
                let Some(tfhd) = child(traf, b"tfhd") else { continue };
                let flags = be32(tfhd, 0) & 0x00FF_FFFF;
                let id = be32(tfhd, 4);
                let mut i = 8;
                if flags & 0x01 != 0 {
                    i += 8;
                }
                if flags & 0x02 != 0 {
                    i += 4;
                }
                let def = if flags & 0x08 != 0 { be32(tfhd, i) } else { trex.get(&id).copied().unwrap_or(0) };
                let base = child(traf, b"tfdt").map(|d| if d.first() == Some(&1) { be64(d, 4) } else { be32(d, 4) as u64 });
                let mut t0 = base.unwrap_or_else(|| end.get(&id).copied().unwrap_or(0));
                for (rt, trun) in boxes(traf) {
                    if &rt != b"trun" {
                        continue;
                    }
                    let fl = be32(trun, 0) & 0x00FF_FFFF;
                    let n = be32(trun, 4) as usize;
                    let mut k = 8;
                    if fl & 0x01 != 0 {
                        k += 4;
                    }
                    if fl & 0x04 != 0 {
                        k += 4;
                    }
                    let per = [0x100u32, 0x200, 0x400, 0x800].iter().filter(|&&m| fl & m != 0).count() * 4;
                    if fl & 0x100 != 0 {
                        for s in 0..n.min(1 << 20) {
                            t0 += be32(trun, k + s * per) as u64;
                        }
                    } else {
                        t0 += def as u64 * n as u64;
                    }
                }
                let e = end.entry(id).or_insert(0);
                *e = (*e).max(t0);
            }
        }
        at += size;
    }
    for tr in out.iter_mut() {
        if tr.media_dur <= 0.0 {
            if let Some(&e) = end.get(&tr.id) {
                tr.media_dur = e as f64 / tr.timescale as f64;
            }
        }
    }
}
