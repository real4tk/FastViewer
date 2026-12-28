// Cutting a part out of an MP3 without decoding it: the MP3 frames (26 ms each at 44.1 kHz) are copied as they are.
//
// An MP3 frame can't stand alone: its sound overlaps the frame before it, and its bytes may begin inside earlier
// frames (the "bit reservoir"). So the copy starts one to three frames early, and a new header frame (a "Xing"
// frame with LAME's fields, as every MP3 encoder writes one) says how many samples at the start and the end don't
// belong: players that play MP3s gaplessly (ffmpeg and everything built on it, browsers, phones, foobar2000) then
// start and stop on the exact sample. Players that don't (Windows' own decoder, so FastViewer itself) play those
// few extra frames too: the part starts up to ~0.08 s early and ends up to 26 ms late, never cut short.
//
// Times are the viewer's, i.e. Windows' decoder's (measured, HANDOFF.md): its output is the decoder's raw output
// from the first frame on, without the first 528 samples; a first frame marked "Info" (the header frame of a
// constant-bit-rate file) is played as a frame of silence, one marked "Xing" is skipped.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hdr {
    /// 3 = MPEG-1, 2 = MPEG-2, 0 = MPEG-2.5
    pub version: u8,
    pub crc: bool,
    pub kbps: u32,
    pub rate: u32,
    pub mono: bool,
    pub size: usize,
}

impl Hdr {
    pub fn spf(&self) -> usize {
        if self.version == 3 { 1152 } else { 576 }
    }
    pub fn side(&self) -> usize {
        match (self.version == 3, self.mono) {
            (true, false) => 32,
            (true, true) => 17,
            (false, false) => 17,
            (false, true) => 9,
        }
    }
    /// Bytes of a frame that hold sound data (the reservoir counts these).
    fn room(&self) -> usize {
        self.size.saturating_sub(4 + if self.crc { 2 } else { 0 } + self.side())
    }
}

const KBPS1: [u32; 15] = [0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
const KBPS2: [u32; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];

fn frame_size(version: u8, kbps: u32, rate: u32, pad: bool) -> usize {
    ((if version == 3 { 144000 } else { 72000 }) * kbps / rate) as usize + pad as usize
}

/// A Layer III frame header at `at`.
pub fn header(b: &[u8], at: usize) -> Option<Hdr> {
    if at + 4 > b.len() || b[at] != 0xFF || b[at + 1] & 0xE0 != 0xE0 {
        return None;
    }
    let version = (b[at + 1] >> 3) & 3;
    let layer = (b[at + 1] >> 1) & 3;
    if version == 1 || layer != 1 {
        return None;
    }
    let bi = (b[at + 2] >> 4) as usize;
    let ri = ((b[at + 2] >> 2) & 3) as usize;
    if bi == 0 || bi == 15 || ri == 3 {
        return None;
    }
    let kbps = if version == 3 { KBPS1[bi] } else { KBPS2[bi] };
    let rate = [44100u32, 48000, 32000][ri] >> match version {
        3 => 0,
        2 => 1,
        _ => 2,
    };
    let pad = b[at + 2] & 2 != 0;
    Some(Hdr { version, crc: b[at + 1] & 1 == 0, kbps, rate, mono: b[at + 3] >> 6 == 3, size: frame_size(version, kbps, rate, pad) })
}

#[derive(Clone, Debug, Default)]
pub struct Lame {
    pub version: [u8; 9],
    pub method: u8,
    pub lowpass: u8,
    pub flags: u8,
    pub misc: u8,
    pub preset: [u8; 2],
    pub delay: u32,
    pub padding: u32,
    /// The player trims by these (the version starts with LAME, Lavf or Lavc).
    pub trims: bool,
}

pub struct Mp3<'a> {
    pub b: &'a [u8],
    /// The ID3v2 tag in front (title, cover): bytes [0, id3).
    pub id3: usize,
    /// The header frame (Xing / Info / VBRI), if the file has one: where, and whether it says "Info".
    pub head: Option<(usize, Hdr)>,
    pub head_is_info: bool,
    pub lame: Option<Lame>,
    /// The sound frames: (where, header).
    pub frames: Vec<(usize, Hdr)>,
    /// An ID3v1 tag (128 bytes) at the very end.
    pub id3v1: bool,
    /// More sound follows after something that isn't a frame (a damaged stretch): the frames listed stop there.
    pub damaged: bool,
}

pub fn looks_like(b: &[u8]) -> bool {
    open(b).map(|m| m.frames.len() >= 3).unwrap_or(false)
}

pub fn open(b: &[u8]) -> Result<Mp3<'_>, String> {
    let id3 = crate::flac::id3_len(b).min(b.len());
    // the first frame: a header that the next frame confirms
    let mut at = id3;
    let limit = (id3 + 256 * 1024).min(b.len());
    let first = loop {
        if at + 4 > limit {
            return Err("no MP3 sound found in this file".into());
        }
        if let Some(h) = header(b, at) {
            if let Some(n) = header(b, at + h.size) {
                if n.version == h.version && n.rate == h.rate {
                    break at;
                }
            }
        }
        at += 1;
    };
    let h0 = header(b, first).unwrap();
    let mut m = Mp3 { b, id3, head: None, head_is_info: false, lame: None, frames: Vec::new(), id3v1: false, damaged: false };
    let mut at = first;
    // a header frame: silence with "Xing" or "Info" behind the side information (or "VBRI" at byte 36)
    {
        let p = first + 4 + h0.side();
        let tag = b.get(p..p + 4);
        let vbri = b.get(first + 36..first + 40) == Some(b"VBRI");
        if tag == Some(b"Xing") || tag == Some(b"Info") || vbri {
            m.head = Some((first, h0));
            m.head_is_info = tag == Some(b"Info");
            at = first + h0.size;
            if !vbri {
                let flags = u32::from_be_bytes(b[p + 4..p + 8].try_into().unwrap());
                let mut q = p + 8;
                for (bit, len) in [(1u32, 4usize), (2, 4), (4, 100), (8, 4)] {
                    if flags & bit != 0 {
                        q += len;
                    }
                }
                if q + 36 <= first + h0.size && q + 36 <= b.len() {
                    let e = &b[q..q + 36];
                    let d = ((e[21] as u32) << 16) | ((e[22] as u32) << 8) | e[23] as u32;
                    let mut version = [0u8; 9];
                    version.copy_from_slice(&e[..9]);
                    let trims = matches!(&version[..4], b"LAME" | b"Lavf" | b"Lavc");
                    if version.iter().any(|c| *c != 0) {
                        m.lame = Some(Lame { version, method: e[9], lowpass: e[10], flags: e[19], misc: e[24], preset: [e[26], e[27]], delay: d >> 12, padding: d & 4095, trims });
                    }
                }
            }
        }
    }
    while let Some(h) = header(b, at) {
        if h.version != h0.version || h.rate != h0.rate || at + h.size > b.len() {
            break;
        }
        m.frames.push((at, h));
        at += h.size;
    }
    if m.frames.is_empty() {
        return Err("no MP3 sound found in this file".into());
    }
    m.id3v1 = b.len() >= 128 + at && &b[b.len() - 128..b.len() - 125] == b"TAG";
    // what follows the last frame: tags are fine; more frames further on mean a damaged stretch in between
    let rest = &b[at..];
    let tag = rest.starts_with(b"TAG") || rest.starts_with(b"APETAGEX") || rest.starts_with(b"LYRICSBEGIN") || rest.starts_with(b"ID3") || rest.starts_with(b"3DI");
    if !tag && rest.len() > 8 {
        let end = (at + 256 * 1024).min(b.len().saturating_sub(4));
        let mut p = at + 1;
        while p < end {
            if b[p] == 0xFF {
                if let Some(h) = header(b, p) {
                    if h.version == h0.version && h.rate == h0.rate && header(b, p + h.size).map(|n| n.version == h.version && n.rate == h.rate).unwrap_or(false) {
                        m.damaged = true;
                        break;
                    }
                }
            }
            p += 1;
        }
    }
    Ok(m)
}

/// How far back before its own header a frame's sound data begins (bytes of earlier frames' data).
fn data_begin(b: &[u8], at: usize, h: &Hdr) -> usize {
    let p = at + 4 + if h.crc { 2 } else { 0 };
    if p + 2 > b.len() {
        return 0;
    }
    if h.version == 3 { ((b[p] as usize) << 1) | (b[p + 1] >> 7) as usize } else { b[p] as usize }
}

fn crc16_arc(seed: u16, b: &[u8]) -> u16 {
    let mut c = seed;
    for &x in b {
        c ^= x as u16;
        for _ in 0..8 {
            c = if c & 1 != 0 { (c >> 1) ^ 0xA001 } else { c >> 1 };
        }
    }
    c
}

#[derive(Clone, Debug, Default)]
pub struct CutStats {
    pub seconds: f64,
    pub rate: u32,
    pub frames: usize,
    /// Frames in front of the part that players which don't trim will also play.
    pub lead_frames: usize,
    pub delay: u32,
    pub padding: u32,
}

/// The part [from, to) seconds (the viewer's times) as an MP3 of its own.
pub fn cut(b: &[u8], from: f64, to: f64) -> Result<(Vec<u8>, CutStats), String> {
    let m = open(b)?;
    if m.damaged {
        return Err("needs encoding: it has a damaged stretch".into());
    }
    let h0 = m.frames[0].1;
    let (spf, rate) = (h0.spf() as i64, h0.rate as f64);
    let nf = m.frames.len() as i64;
    let total = nf * spf;
    let shown_first = 528 - if m.head_is_info { spf } else { 0 }; // the raw sample the viewer's time 0 is
    let lame = m.lame.as_ref().filter(|l| l.trims);
    let mut rs = (from * rate).round() as i64 + shown_first;
    let mut re = (to * rate).round() as i64 + shown_first;
    if from < 0.0005 {
        // from the very start: where the original's own sound starts
        rs = lame.map(|l| l.delay as i64 + 529).unwrap_or(0);
    }
    let shown_total = total - shown_first;
    if (to * rate).round() as i64 >= shown_total - 2 {
        re = lame.map(|l| total - l.padding as i64 + 529).unwrap_or(total);
    }
    let rs = rs.clamp(0, total - 1);
    let re = re.clamp(rs + 1, total);
    let f0 = rs / spf;
    // one frame before for the overlap; more while a needed frame's data begins before what is kept
    let mut first = (f0 - 1).max(0);
    let fits = |first: i64| rs - first * spf - 529 <= 4095;
    'again: loop {
        let mut have = 0usize;
        for g in first..nf {
            let (at, h) = m.frames[g as usize];
            if g >= (f0 - 1).max(0) && data_begin(b, at, &h) > have {
                if first > 0 && fits(first - 1) {
                    first -= 1;
                    continue 'again;
                }
                break;
            }
            have += h.room();
            if have >= 511 && g >= f0 {
                break;
            }
        }
        break;
    }
    let delay = (rs - first * spf - 529).max(0);
    let fe = ((re - 1) / spf).min(nf - 1);
    let count = fe - first + 1;
    let padding = (count * spf + 529 - (re - first * spf)).clamp(0, 4095);
    let a = m.frames[first as usize].0;
    let (last_at, last_h) = m.frames[fe as usize];
    let audio = &b[a..last_at + last_h.size];

    // --- the header frame
    let mut hb = [b[a], b[a + 1] | 1, b[a + 2], b[a + 3]]; // no check sum
    let hf = m.frames[first as usize].1;
    let need = 4 + hf.side() + 120 + 36;
    let table = if hf.version == 3 { KBPS1 } else { KBPS2 };
    let (mut bi, mut size) = (14usize, 0usize);
    for (i, k) in table.iter().enumerate().skip(1) {
        let s = frame_size(hf.version, *k, hf.rate, false);
        if s >= need {
            bi = i;
            size = s;
            break;
        }
    }
    if size < need {
        return Err("needs encoding: this MP3's frames are too small to carry the cut's header".into());
    }
    hb[2] = ((bi as u8) << 4) | (hb[2] & 0x0C);
    let mut x = vec![0u8; size];
    x[..4].copy_from_slice(&hb);
    let p = 4 + hf.side();
    x[p..p + 4].copy_from_slice(b"Xing");
    x[p + 4..p + 8].copy_from_slice(&15u32.to_be_bytes());
    x[p + 8..p + 12].copy_from_slice(&(count as u32).to_be_bytes());
    let bytes = (audio.len() + size) as u32;
    x[p + 12..p + 16].copy_from_slice(&bytes.to_be_bytes());
    for i in 0..100usize {
        let fi = first as usize + i * count as usize / 100;
        let off = m.frames[fi].0 - a + size;
        x[p + 16 + i] = ((off as u64 * 256 / bytes.max(1) as u64).min(255)) as u8;
    }
    let e = p + 120;
    let varies = m.frames[first as usize..=fe as usize].iter().any(|f| f.1.kbps != hf.kbps);
    match &m.lame {
        Some(l) => {
            x[e..e + 9].copy_from_slice(if l.trims { &l.version } else { b"LAME3.100" });
            x[e + 9] = l.method;
            x[e + 10] = l.lowpass;
            x[e + 19] = l.flags;
            x[e + 24] = l.misc;
            x[e + 26..e + 28].copy_from_slice(&l.preset);
        }
        None => {
            x[e..e + 9].copy_from_slice(b"LAME3.100");
            x[e + 9] = if varies { 4 } else { 1 };
        }
    }
    x[e + 20] = hf.kbps.min(255) as u8;
    let d = ((delay as u32) << 12) | padding as u32;
    x[e + 21..e + 24].copy_from_slice(&d.to_be_bytes()[1..]);
    x[e + 28..e + 32].copy_from_slice(&bytes.to_be_bytes());
    let music = crc16_arc(0, audio);
    x[e + 32..e + 34].copy_from_slice(&music.to_be_bytes());
    let tag = crc16_arc(0, &x[..e + 34]);
    x[e + 34..e + 36].copy_from_slice(&tag.to_be_bytes());

    let mut out = Vec::with_capacity(m.id3 + size + audio.len() + 128);
    out.extend_from_slice(&b[..m.id3]);
    out.extend_from_slice(&x);
    out.extend_from_slice(audio);
    if m.id3v1 {
        out.extend_from_slice(&b[b.len() - 128..]);
    }
    let kept = count * spf - (delay + 529) - (padding - 529).max(0);
    Ok((out, CutStats { seconds: kept.max(0) as f64 / rate, rate: h0.rate, frames: count as usize, lead_frames: (f0 - first) as usize, delay: delay as u32, padding: padding as u32 }))
}
