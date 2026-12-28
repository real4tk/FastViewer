// FLAC, read and written by hand, to cut a part out of a FLAC file that stays FLAC and starts and ends on the exact
// sample:
//   - every frame that lies whole inside the part is copied as it is (only the number in its header and its two
//     check sums are written anew);
//   - the frame the part starts in and the one it ends in are decoded and the samples inside the part are written as
//     new (lossless) frames, so the cut is on the sample, not on a frame (frames are ~90 ms long);
//   - STREAMINFO gets the new length, block sizes and the MD5 of the samples; tags and the cover picture stay.
// A frame of another length than the rest may only stand at the end of a "fixed block size" stream, so a part that
// starts inside a frame is written as a "variable block size" stream (every header then carries its first sample's
// number instead of the frame's): plain FLAC, read by ffmpeg, libFLAC and Windows' own decoder (checked).
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Debug, Default)]
pub struct Info {
    pub rate: u32,
    pub channels: u32,
    pub bps: u32,
    pub total: u64,
    pub min_block: u32,
    pub max_block: u32,
    pub md5: [u8; 16],
}

pub struct Flac<'a> {
    pub b: &'a [u8],
    pub info: Info,
    /// The other metadata blocks (type, body), in order.
    pub meta: Vec<(u8, &'a [u8])>,
    /// Where the first frame starts.
    pub first: usize,
}

/// Is this a FLAC file (after an ID3 tag some files carry in front)?
pub fn looks_like(head: &[u8]) -> bool {
    let at = id3_len(head);
    head.len() >= at + 4 && &head[at..at + 4] == b"fLaC"
}

/// The length of an ID3v2 tag at the start (0 = none).
pub fn id3_len(b: &[u8]) -> usize {
    if b.len() >= 10 && &b[0..3] == b"ID3" && b[6..10].iter().all(|x| *x < 0x80) {
        let n = ((b[6] as usize) << 21) | ((b[7] as usize) << 14) | ((b[8] as usize) << 7) | b[9] as usize;
        10 + n + if b[5] & 0x10 != 0 { 10 } else { 0 }
    } else {
        0
    }
}

/// A FLAC file's length in seconds from the start of the file (STREAMINFO is the first block), if it says.
pub fn length(head: &[u8]) -> Option<f64> {
    let at = id3_len(head) + 8;
    let body = head.get(at..at + 34)?;
    if &head[at - 8..at - 4] != b"fLaC" || head[at - 4] & 0x7F != 0 {
        return None;
    }
    let x = u64::from_be_bytes(body[10..18].try_into().unwrap());
    let (rate, total) = ((x >> 44) as f64, (x & 0xF_FFFF_FFFF) as f64);
    if rate > 0.0 && total > 0.0 { Some(total / rate) } else { None }
}

pub fn open(b: &[u8]) -> Result<Flac<'_>, String> {
    let mut at = id3_len(b);
    if b.len() < at + 4 || &b[at..at + 4] != b"fLaC" {
        return Err("not a FLAC file".into());
    }
    at += 4;
    let mut info: Option<Info> = None;
    let mut meta = Vec::new();
    loop {
        if at + 4 > b.len() {
            return Err("the FLAC file's header is cut short".into());
        }
        let last = b[at] & 0x80 != 0;
        let kind = b[at] & 0x7F;
        let len = ((b[at + 1] as usize) << 16) | ((b[at + 2] as usize) << 8) | b[at + 3] as usize;
        at += 4;
        if at + len > b.len() {
            return Err("the FLAC file's header is cut short".into());
        }
        let body = &b[at..at + len];
        at += len;
        if kind == 0 && len >= 34 && info.is_none() {
            let x = u64::from_be_bytes(body[10..18].try_into().unwrap());
            let mut md5 = [0u8; 16];
            md5.copy_from_slice(&body[18..34]);
            info = Some(Info {
                min_block: u16::from_be_bytes([body[0], body[1]]) as u32,
                max_block: u16::from_be_bytes([body[2], body[3]]) as u32,
                rate: (x >> 44) as u32,
                channels: ((x >> 41) & 7) as u32 + 1,
                bps: ((x >> 36) & 31) as u32 + 1,
                total: x & 0xF_FFFF_FFFF,
                md5,
            });
        } else if kind != 0 {
            meta.push((kind, body));
        }
        if last {
            break;
        }
    }
    let info = info.ok_or("the FLAC file has no STREAMINFO")?;
    if info.rate == 0 || info.bps < 4 {
        return Err("the FLAC file's STREAMINFO makes no sense".into());
    }
    Ok(Flac { b, info, meta, first: at })
}

// ------------------------------------------------------------------------------------------------- bits

struct Br<'a> {
    b: &'a [u8],
    pos: usize,
}

impl<'a> Br<'a> {
    #[inline]
    fn peek(&self) -> u64 {
        let i = self.pos >> 3;
        if i + 8 <= self.b.len() {
            u64::from_be_bytes(self.b[i..i + 8].try_into().unwrap())
        } else {
            let mut t = [0u8; 8];
            let n = self.b.len().saturating_sub(i);
            t[..n].copy_from_slice(&self.b[i..]);
            u64::from_be_bytes(t)
        }
    }
    /// Up to 56 bits.
    #[inline]
    fn bits(&mut self, n: u32) -> Result<u64, ()> {
        if n == 0 {
            return Ok(0);
        }
        if self.pos + n as usize > self.b.len() * 8 {
            return Err(());
        }
        let w = self.peek() << (self.pos & 7);
        self.pos += n as usize;
        Ok(w >> (64 - n))
    }
    #[inline]
    fn sbits(&mut self, n: u32) -> Result<i64, ()> {
        if n == 0 {
            return Ok(0);
        }
        let v = self.bits(n)?;
        Ok(((v << (64 - n)) as i64) >> (64 - n))
    }
    /// Zero bits up to the next one bit (which is taken too).
    #[inline]
    fn unary(&mut self) -> Result<u32, ()> {
        let mut total = 0u32;
        loop {
            if self.pos >= self.b.len() * 8 {
                return Err(());
            }
            let sh = (self.pos & 7) as u32;
            let w = self.peek() << sh;
            let valid = 64 - sh;
            let lz = w.leading_zeros();
            if lz < valid {
                self.pos += lz as usize + 1;
                return Ok(total + lz);
            }
            total += valid;
            self.pos += valid as usize;
            if total > 1 << 26 {
                return Err(());
            }
        }
    }
}

struct Bw {
    out: Vec<u8>,
    acc: u64,
    n: u32,
}

impl Bw {
    fn new() -> Bw {
        Bw { out: Vec::new(), acc: 0, n: 0 }
    }
    /// Up to 32 bits.
    #[inline]
    fn put(&mut self, v: u64, bits: u32) {
        if bits == 0 {
            return;
        }
        self.acc = (self.acc << bits) | (v & ((1u64 << bits) - 1));
        self.n += bits;
        while self.n >= 8 {
            self.n -= 8;
            self.out.push((self.acc >> self.n) as u8);
        }
    }
    fn put_wide(&mut self, v: u64, bits: u32) {
        if bits > 32 {
            self.put(v >> 32, bits - 32);
            self.put(v & 0xFFFF_FFFF, 32);
        } else {
            self.put(v, bits);
        }
    }
    fn unary(&mut self, mut q: u64) {
        while q >= 32 {
            self.put(0, 32);
            q -= 32;
        }
        self.put(1, q as u32 + 1);
    }
    fn align(&mut self) {
        if self.n > 0 {
            self.put(0, 8 - self.n);
        }
    }
}

fn crc8(b: &[u8]) -> u8 {
    let mut c = 0u8;
    for &x in b {
        c ^= x;
        for _ in 0..8 {
            c = if c & 0x80 != 0 { (c << 1) ^ 0x07 } else { c << 1 };
        }
    }
    c
}

fn crc16_table() -> &'static [u16; 256] {
    static T: std::sync::OnceLock<[u16; 256]> = std::sync::OnceLock::new();
    T.get_or_init(|| {
        let mut t = [0u16; 256];
        for (i, e) in t.iter_mut().enumerate() {
            let mut c = (i as u16) << 8;
            for _ in 0..8 {
                c = if c & 0x8000 != 0 { (c << 1) ^ 0x8005 } else { c << 1 };
            }
            *e = c;
        }
        t
    })
}

fn crc16(b: &[u8]) -> u16 {
    let t = crc16_table();
    let mut c = 0u16;
    for &x in b {
        c = (c << 8) ^ t[((c >> 8) as u8 ^ x) as usize];
    }
    c
}

/// A number as FLAC's frame headers hold it (UTF-8's scheme stretched to 36 bits).
fn put_number(out: &mut Vec<u8>, v: u64) {
    if v < 0x80 {
        out.push(v as u8);
        return;
    }
    let bytes = if v < 0x800 {
        2
    } else if v < 0x1_0000 {
        3
    } else if v < 0x20_0000 {
        4
    } else if v < 0x400_0000 {
        5
    } else if v < 0x8000_0000 {
        6
    } else {
        7
    };
    let lead_bits = if bytes == 7 { 0 } else { 7 - bytes };
    let lead_mask: u8 = !(0xFFu8 >> bytes);
    let top = if lead_bits == 0 { 0 } else { ((v >> (6 * (bytes - 1))) as u8) & ((1u8 << lead_bits) - 1) };
    out.push(lead_mask | top);
    for k in (0..bytes - 1).rev() {
        out.push(0x80 | ((v >> (6 * k)) & 0x3F) as u8);
    }
}

fn get_number(b: &[u8], at: usize) -> Option<(u64, usize)> {
    let f = *b.get(at)?;
    if f < 0x80 {
        return Some((f as u64, 1));
    }
    let n = f.leading_ones() as usize;
    if !(2..=7).contains(&n) {
        return None;
    }
    let mut v = if n == 7 { 0 } else { (f & (0xFF >> (n + 1))) as u64 };
    for k in 1..n {
        let c = *b.get(at + k)?;
        if c & 0xC0 != 0x80 {
            return None;
        }
        v = (v << 6) | (c & 0x3F) as u64;
    }
    Some((v, n))
}

// ------------------------------------------------------------------------------------------------- one frame

#[derive(Clone, Debug, Default)]
pub struct Frame {
    pub start: usize,
    pub end: usize,
    /// The header carries its first sample's number (else the frame's).
    pub variable: bool,
    pub number: u64,
    pub block: u32,
    /// The header's length with its check sum; where the number sits in it and how long it is.
    pub hdr_len: usize,
    num_at: usize,
    num_len: usize,
}

/// Reads the frame at `start` whole (check sums verified); its samples go into `pcm` (one list per channel).
pub fn frame(b: &[u8], start: usize, info: &Info, pcm: &mut Vec<Vec<i32>>) -> Result<Frame, String> {
    let bad = |what: &str| format!("the FLAC frame at byte {start} is damaged ({what})");
    if start + 6 > b.len() || b[start] != 0xFF || b[start + 1] & 0xFE != 0xF8 {
        return Err(bad("no frame start"));
    }
    let variable = b[start + 1] & 1 == 1;
    let (bs_code, sr_code) = (b[start + 2] >> 4, b[start + 2] & 15);
    let (ch_code, ss_code) = (b[start + 3] >> 4, (b[start + 3] >> 1) & 7);
    if b[start + 3] & 1 != 0 || bs_code == 0 || sr_code == 15 || ss_code == 3 {
        return Err(bad("reserved header values"));
    }
    let (number, num_len) = get_number(b, start + 4).ok_or_else(|| bad("frame number"))?;
    let mut at = start + 4 + num_len;
    let need = |n: usize, at: usize| if at + n > b.len() { Err(bad("cut short")) } else { Ok(()) };
    let block: u32 = match bs_code {
        1 => 192,
        2..=5 => 576 << (bs_code - 2),
        6 => {
            need(1, at)?;
            at += 1;
            b[at - 1] as u32 + 1
        }
        7 => {
            need(2, at)?;
            at += 2;
            u16::from_be_bytes([b[at - 2], b[at - 1]]) as u32 + 1
        }
        _ => 256 << (bs_code - 8),
    };
    at += match sr_code {
        12 => 1,
        13 | 14 => 2,
        _ => 0,
    };
    need(1, at)?;
    if crc8(&b[start..at]) != b[at] {
        return Err(bad("header check sum"));
    }
    at += 1;
    let hdr_len = at - start;
    let bps = match ss_code {
        0 => info.bps,
        1 => 8,
        2 => 12,
        4 => 16,
        5 => 20,
        6 => 24,
        _ => 32,
    };
    let channels = if ch_code < 8 { ch_code as u32 + 1 } else if ch_code <= 10 { 2 } else { return Err(bad("reserved channel layout")) };
    if channels != info.channels {
        return Err(bad("the number of channels changes"));
    }
    let n = block as usize;
    let mut br = Br { b, pos: at * 8 };
    let mut chans: Vec<Vec<i64>> = Vec::with_capacity(channels as usize);
    for c in 0..channels {
        let side = (ch_code == 8 && c == 1) || (ch_code == 9 && c == 0) || (ch_code == 10 && c == 1);
        let mut s = vec![0i64; n];
        subframe(&mut br, &mut s, bps + side as u32).map_err(|_| bad("sample data"))?;
        chans.push(s);
    }
    let end_bits = (br.pos + 7) & !7;
    let body_end = end_bits / 8;
    if body_end + 2 > b.len() {
        return Err(bad("cut short"));
    }
    if crc16(&b[start..body_end]) != u16::from_be_bytes([b[body_end], b[body_end + 1]]) {
        return Err(bad("check sum"));
    }
    match ch_code {
        8 => {
            let (l, r) = chans.split_at_mut(1);
            for i in 0..n {
                r[0][i] = l[0][i] - r[0][i];
            }
        }
        9 => {
            let (l, r) = chans.split_at_mut(1);
            for i in 0..n {
                l[0][i] += r[0][i];
            }
        }
        10 => {
            let (l, r) = chans.split_at_mut(1);
            for i in 0..n {
                let side = r[0][i];
                let mid = (l[0][i] << 1) | (side & 1);
                l[0][i] = (mid + side) >> 1;
                r[0][i] = (mid - side) >> 1;
            }
        }
        _ => {}
    }
    pcm.clear();
    for c in chans {
        pcm.push(c.into_iter().map(|v| v as i32).collect());
    }
    Ok(Frame { start, end: body_end + 2, variable, number, block, hdr_len, num_at: start + 4, num_len })
}

fn subframe(br: &mut Br, s: &mut [i64], bps: u32) -> Result<(), ()> {
    if br.bits(1)? != 0 {
        return Err(());
    }
    let kind = br.bits(6)? as u32;
    let mut wasted = 0u32;
    if br.bits(1)? == 1 {
        wasted = br.unary()? + 1;
    }
    if wasted >= bps {
        return Err(());
    }
    let bps = bps - wasted;
    let n = s.len();
    match kind {
        0 => {
            let v = br.sbits(bps)?;
            s.iter_mut().for_each(|x| *x = v);
        }
        1 => {
            for x in s.iter_mut() {
                *x = br.sbits(bps)?;
            }
        }
        8..=12 => {
            let order = (kind - 8) as usize;
            if order > n {
                return Err(());
            }
            for x in s[..order].iter_mut() {
                *x = br.sbits(bps)?;
            }
            residual(br, s, order)?;
            match order {
                0 => {}
                1 => {
                    for i in 1..n {
                        s[i] += s[i - 1];
                    }
                }
                2 => {
                    for i in 2..n {
                        s[i] += 2 * s[i - 1] - s[i - 2];
                    }
                }
                3 => {
                    for i in 3..n {
                        s[i] += 3 * s[i - 1] - 3 * s[i - 2] + s[i - 3];
                    }
                }
                _ => {
                    for i in 4..n {
                        s[i] += 4 * s[i - 1] - 6 * s[i - 2] + 4 * s[i - 3] - s[i - 4];
                    }
                }
            }
        }
        32..=63 => {
            let order = (kind - 31) as usize;
            if order > n {
                return Err(());
            }
            for x in s[..order].iter_mut() {
                *x = br.sbits(bps)?;
            }
            let precision = br.bits(4)? as u32 + 1;
            if precision == 16 {
                return Err(());
            }
            let shift = br.sbits(5)?;
            if shift < 0 {
                return Err(());
            }
            let mut coef = [0i64; 32];
            for c in coef[..order].iter_mut() {
                *c = br.sbits(precision)?;
            }
            residual(br, s, order)?;
            for i in order..n {
                let mut sum = 0i64;
                for (j, c) in coef[..order].iter().enumerate() {
                    sum += c * s[i - 1 - j];
                }
                s[i] += sum >> shift;
            }
        }
        _ => return Err(()),
    }
    if wasted > 0 {
        s.iter_mut().for_each(|x| *x <<= wasted);
    }
    Ok(())
}

fn residual(br: &mut Br, s: &mut [i64], order: usize) -> Result<(), ()> {
    let n = s.len();
    let method = br.bits(2)?;
    if method > 1 {
        return Err(());
    }
    let (pbits, esc) = if method == 0 { (4, 15) } else { (5, 31) };
    let porder = br.bits(4)? as u32;
    let parts = 1usize << porder;
    if n % parts != 0 && porder > 0 || (n >> porder) < order && porder > 0 {
        return Err(());
    }
    let mut i = order;
    for p in 0..parts {
        let count = if porder == 0 { n - order } else if p == 0 { (n >> porder) - order } else { n >> porder };
        let k = br.bits(pbits)? as u32;
        if i + count > n {
            return Err(());
        }
        if k == esc {
            let nb = br.bits(5)? as u32;
            for x in s[i..i + count].iter_mut() {
                *x = br.sbits(nb)?;
            }
        } else {
            for x in s[i..i + count].iter_mut() {
                let q = br.unary()? as u64;
                let u = (q << k) | br.bits(k)?;
                *x = ((u >> 1) as i64) ^ -((u & 1) as i64);
            }
        }
        i += count;
    }
    Ok(())
}

// ------------------------------------------------------------------------------------------------- writing a frame

fn rate_code(rate: u32) -> u8 {
    match rate {
        88200 => 1,
        176400 => 2,
        192000 => 3,
        8000 => 4,
        16000 => 5,
        22050 => 6,
        24000 => 7,
        32000 => 8,
        44100 => 9,
        48000 => 10,
        96000 => 11,
        _ => 0,
    }
}

fn size_code(bps: u32) -> u8 {
    match bps {
        8 => 1,
        12 => 2,
        16 => 4,
        20 => 5,
        24 => 6,
        32 => 7,
        _ => 0,
    }
}

/// One new frame holding `ch` (one list per channel, all as long), lossless: per channel the best of FLAC's fixed
/// predictors with Rice-coded differences, or the plain samples when that isn't smaller.
pub fn encode_frame(info: &Info, variable: bool, number: u64, ch: &[Vec<i32>]) -> Vec<u8> {
    let n = ch[0].len();
    let mut head = vec![0xFF, 0xF8 | variable as u8];
    let bs_code: u8 = if n <= 256 { 6 } else { 7 };
    head.push((bs_code << 4) | rate_code(info.rate));
    head.push((((ch.len() - 1) as u8) << 4) | (size_code(info.bps) << 1));
    put_number(&mut head, number);
    if bs_code == 6 {
        head.push((n - 1) as u8);
    } else {
        head.extend_from_slice(&((n - 1) as u16).to_be_bytes());
    }
    let c = crc8(&head);
    head.push(c);
    let mut w = Bw::new();
    w.out = head;
    let bps = info.bps;
    for s in ch {
        // the differences each predictor leaves, and what they cost
        let mut best: (u64, usize, u32) = (8 + n as u64 * bps as u64, usize::MAX, 0); // (bits, order, rice k): verbatim
        let same = s.iter().all(|v| *v == s[0]);
        let mut res: Vec<Vec<i64>> = Vec::new();
        if !same {
            let x: Vec<i64> = s.iter().map(|v| *v as i64).collect();
            res.push(x.clone());
            for order in 1..=4usize {
                if order >= n {
                    break;
                }
                let prev = &res[order - 1];
                let mut r = vec![0i64; n];
                for i in order..n {
                    r[i] = prev[i] - prev[i - 1];
                }
                res.push(r);
            }
            for (order, r) in res.iter().enumerate() {
                let body = &r[order..];
                if body.iter().any(|v| *v >= (1 << 30) || *v < -(1 << 30)) {
                    continue;
                }
                let sum: u64 = body.iter().map(|v| ((v << 1) ^ (v >> 63)) as u64).sum();
                let mean = sum / body.len().max(1) as u64;
                let guess = 64 - mean.leading_zeros().min(63) - if mean > 0 { 1 } else { 0 };
                for k in guess.saturating_sub(1)..=(guess + 1).min(30) {
                    let cost: u64 = body.iter().map(|v| ((((v << 1) ^ (v >> 63)) as u64) >> k) + 1 + k as u64).sum();
                    let total = 8 + order as u64 * bps as u64 + 2 + 4 + if k > 14 { 5 } else { 4 } + cost;
                    if total < best.0 {
                        best = (total, order, k);
                    }
                }
            }
        }
        if same {
            w.put(0, 8); // constant
            w.put_wide(s[0] as i64 as u64 & ((1u64 << bps) - 1), bps);
        } else if best.1 == usize::MAX {
            w.put(1 << 1, 8); // verbatim
            for v in s {
                w.put_wide(*v as i64 as u64 & ((1u64 << bps) - 1), bps);
            }
        } else {
            let (order, k) = (best.1, best.2);
            w.put(((8 + order as u64) << 1) & 0xFF, 8);
            for v in &s[..order] {
                w.put_wide(*v as i64 as u64 & ((1u64 << bps) - 1), bps);
            }
            if k > 14 {
                w.put(1, 2);
                w.put(0, 4);
                w.put(k as u64, 5);
            } else {
                w.put(0, 2);
                w.put(0, 4);
                w.put(k as u64, 4);
            }
            for v in &res[order][order..] {
                let u = ((v << 1) ^ (v >> 63)) as u64;
                w.unary(u >> k);
                w.put(u, k);
            }
        }
    }
    w.align();
    let c = crc16(&w.out);
    w.out.extend_from_slice(&c.to_be_bytes());
    w.out
}

/// A frame of the original with another number in its header (and the kind of number said by `variable`).
fn renumbered(b: &[u8], f: &Frame, variable: bool, number: u64) -> Vec<u8> {
    let mut out = Vec::with_capacity(f.end - f.start + 8);
    out.extend_from_slice(&b[f.start..f.num_at]);
    out[1] = (out[1] & 0xFE) | variable as u8;
    put_number(&mut out, number);
    out.extend_from_slice(&b[f.num_at + f.num_len..f.start + f.hdr_len - 1]);
    let c = crc8(&out);
    out.push(c);
    out.extend_from_slice(&b[f.start + f.hdr_len..f.end - 2]);
    let c = crc16(&out);
    out.extend_from_slice(&c.to_be_bytes());
    out
}

// ------------------------------------------------------------------------------------------------- MD5

pub struct Md5 {
    s: [u32; 4],
    buf: Vec<u8>,
    len: u64,
}

impl Md5 {
    pub fn new() -> Md5 {
        Md5 { s: [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476], buf: Vec::with_capacity(64), len: 0 }
    }
    fn block(&mut self, p: &[u8]) {
        const R: [u32; 64] = [7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21];
        static K: std::sync::OnceLock<[u32; 64]> = std::sync::OnceLock::new();
        let k = K.get_or_init(|| {
            let mut t = [0u32; 64];
            for (i, e) in t.iter_mut().enumerate() {
                *e = ((i as f64 + 1.0).sin().abs() * 4294967296.0) as u32;
            }
            t
        });
        let mut m = [0u32; 16];
        for (i, e) in m.iter_mut().enumerate() {
            *e = u32::from_le_bytes(p[i * 4..i * 4 + 4].try_into().unwrap());
        }
        let [mut a, mut b, mut c, mut d] = self.s;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let t = d;
            d = c;
            c = b;
            b = b.wrapping_add(a.wrapping_add(f).wrapping_add(k[i]).wrapping_add(m[g]).rotate_left(R[i]));
            a = t;
        }
        self.s[0] = self.s[0].wrapping_add(a);
        self.s[1] = self.s[1].wrapping_add(b);
        self.s[2] = self.s[2].wrapping_add(c);
        self.s[3] = self.s[3].wrapping_add(d);
    }
    pub fn update(&mut self, mut p: &[u8]) {
        self.len += p.len() as u64;
        if !self.buf.is_empty() {
            let take = (64 - self.buf.len()).min(p.len());
            self.buf.extend_from_slice(&p[..take]);
            p = &p[take..];
            if self.buf.len() == 64 {
                let b = std::mem::take(&mut self.buf);
                self.block(&b);
                self.buf = b;
                self.buf.clear();
            }
        }
        while p.len() >= 64 {
            let (a, rest) = p.split_at(64);
            self.block(a);
            p = rest;
        }
        self.buf.extend_from_slice(p);
    }
    pub fn finish(mut self) -> [u8; 16] {
        let bits = self.len.wrapping_mul(8);
        let mut tail = vec![0x80u8];
        while (self.buf.len() + tail.len()) % 64 != 56 {
            tail.push(0);
        }
        tail.extend_from_slice(&bits.to_le_bytes());
        let mut all = std::mem::take(&mut self.buf);
        all.extend_from_slice(&tail);
        for c in all.chunks(64) {
            self.block(c);
        }
        let mut out = [0u8; 16];
        for (i, v) in self.s.iter().enumerate() {
            out[i * 4..i * 4 + 4].copy_from_slice(&v.to_le_bytes());
        }
        out
    }
    /// Samples as FLAC's MD5 counts them: channel by channel within each sample, low byte first, whole bytes.
    pub fn samples(&mut self, ch: &[Vec<i32>], from: usize, to: usize, bps: u32, scratch: &mut Vec<u8>) {
        let bytes = bps.div_ceil(8) as usize;
        scratch.clear();
        for i in from..to {
            for c in ch {
                scratch.extend_from_slice(&c[i].to_le_bytes()[..bytes]);
            }
        }
        self.update(scratch);
    }
}

// ------------------------------------------------------------------------------------------------- the cut

#[derive(Clone, Debug, Default)]
pub struct CutStats {
    pub samples: u64,
    pub rate: u32,
    pub frames_copied: u64,
    pub frames_new: u64,
}

/// The samples [a, b) of a FLAC file as a FLAC file of their own.
pub fn cut(b: &[u8], a: u64, end: u64, cancel: &AtomicBool, progress: &mut dyn FnMut(f64)) -> Result<(Vec<u8>, CutStats), String> {
    let fl = open(b)?;
    let info = &fl.info;
    let mut pos = fl.first;
    let mut at = 0u64; // the sample the frame at `pos` starts with
    let mut pcm: Vec<Vec<i32>> = Vec::new();
    // what goes out, in order: a copied frame of the original, or new samples
    enum Piece {
        Copy(Frame),
        New(Vec<Vec<i32>>),
    }
    let mut pieces: Vec<Piece> = Vec::new();
    let mut md5 = Md5::new();
    let mut scratch = Vec::new();
    let mut head: Option<Vec<Vec<i32>>> = None; // new samples at the start, not yet long enough to stand alone
    let mut count = 0u64;
    let mut all_fixed = true;
    while pos + 6 <= b.len() && at < end {
        if count % 64 == 0 {
            if cancel.load(Ordering::Relaxed) {
                return Err(crate::CANCELLED.into());
            }
            progress(((at as f64) / (end.max(1) as f64)).min(1.0) * 0.9);
        }
        count += 1;
        if b[pos] != 0xFF || b[pos + 1] & 0xFE != 0xF8 {
            // a tag after the sound (ID3v1, APE), or the end. In the middle of the song it is damage: the piece was saved cut
            // short without a word (second code review, O4)
            if info.total > at && !b[pos..].starts_with(b"TAG") && !b[pos..].starts_with(b"APETAGEX") {
                return Err("the file is damaged or incomplete".into());
            }
            break;
        }
        let f = frame(b, pos, info, &mut pcm)?;
        let n = f.block as u64;
        let (fa, fb) = (at, at + n);
        pos = f.end;
        at = fb;
        if fb <= a {
            continue;
        }
        let (ka, kb) = (a.max(fa), end.min(fb)); // the samples of this frame that are kept
        md5.samples(&pcm, (ka - fa) as usize, (kb - fa) as usize, info.bps, &mut scratch);
        let whole = ka == fa && kb == fb;
        let part: Vec<Vec<i32>> = if whole && head.is_none() { Vec::new() } else { pcm.iter().map(|c| c[(ka - fa) as usize..(kb - fa) as usize].to_vec()).collect() };
        match head.take() {
            // (a new first frame shorter than 16 samples isn't allowed unless it is also the last: it takes the
            // next frame's samples along)
            Some(mut h) if h[0].len() < 16 => {
                for (c, p) in h.iter_mut().zip(&part) {
                    c.extend_from_slice(p);
                }
                head = Some(h);
            }
            Some(h) => {
                pieces.push(Piece::New(h));
                if whole {
                    all_fixed &= !f.variable;
                    pieces.push(Piece::Copy(f));
                } else {
                    pieces.push(Piece::New(part));
                }
            }
            None => {
                if whole {
                    all_fixed &= !f.variable;
                    pieces.push(Piece::Copy(f));
                } else if ka > fa {
                    head = Some(part);
                } else {
                    pieces.push(Piece::New(part));
                }
            }
        }
    }
    if let Some(h) = head.take() {
        pieces.push(Piece::New(h));
    }
    if pieces.is_empty() {
        return Err("There is no sound in this part of the song".into());
    }
    // new pieces longer than a frame may be are split
    let mut flat: Vec<Piece> = Vec::new();
    for p in pieces {
        match p {
            Piece::New(s) if s[0].len() > 32768 => {
                let half = s[0].len() / 2;
                flat.push(Piece::New(s.iter().map(|c| c[..half].to_vec()).collect()));
                flat.push(Piece::New(s.iter().map(|c| c[half..].to_vec()).collect()));
            }
            p => flat.push(p),
        }
    }
    let sizes: Vec<u32> = flat
        .iter()
        .map(|p| match p {
            Piece::Copy(f) => f.block,
            Piece::New(s) => s[0].len() as u32,
        })
        .collect();
    // "fixed": every frame as long as the first, but for the last
    let fixed = all_fixed && sizes[..sizes.len() - 1].iter().all(|s| *s == sizes[0]) && *sizes.last().unwrap() <= sizes[0];
    let mut frames: Vec<u8> = Vec::with_capacity(b.len().min(pos) / 2);
    let (mut min_f, mut max_f) = (u32::MAX, 0u32);
    let mut stats = CutStats { rate: info.rate, ..Default::default() };
    let mut sample = 0u64;
    for (i, p) in flat.iter().enumerate() {
        let number = if fixed { i as u64 } else { sample };
        let bytes = match p {
            Piece::Copy(f) => {
                stats.frames_copied += 1;
                renumbered(b, f, !fixed, number)
            }
            Piece::New(s) => {
                stats.frames_new += 1;
                encode_frame(info, !fixed, number, s)
            }
        };
        min_f = min_f.min(bytes.len() as u32);
        max_f = max_f.max(bytes.len() as u32);
        frames.extend_from_slice(&bytes);
        sample += sizes[i] as u64;
    }
    stats.samples = sample;
    let max_block = *sizes.iter().max().unwrap();
    let min_block = if sizes.len() > 1 { *sizes[..sizes.len() - 1].iter().min().unwrap() } else { sizes[0] };
    let mut si = Vec::with_capacity(34);
    si.extend_from_slice(&(min_block.max(16).min(65535) as u16).to_be_bytes());
    si.extend_from_slice(&(max_block.max(16).min(65535) as u16).to_be_bytes());
    si.extend_from_slice(&min_f.to_be_bytes()[1..]);
    si.extend_from_slice(&max_f.to_be_bytes()[1..]);
    let x: u64 = ((info.rate as u64) << 44) | (((info.channels - 1) as u64) << 41) | (((info.bps - 1) as u64) << 36) | (sample & 0xF_FFFF_FFFF);
    si.extend_from_slice(&x.to_be_bytes());
    si.extend_from_slice(&md5.finish());
    // the tags and the cover stay; the seek table (byte places in the old file) and empty padding go
    let keep: Vec<&(u8, &[u8])> = fl.meta.iter().filter(|(k, _)| *k != 3 && *k != 1 && *k != 0).collect();
    let mut out = Vec::with_capacity(frames.len() + 4096);
    out.extend_from_slice(b"fLaC");
    out.push(if keep.is_empty() { 0x80 } else { 0 });
    out.extend_from_slice(&[0, 0, 34]);
    out.extend_from_slice(&si);
    for (i, (k, body)) in keep.iter().enumerate() {
        out.push(*k | if i + 1 == keep.len() { 0x80 } else { 0 });
        out.extend_from_slice(&(body.len() as u32).to_be_bytes()[1..]);
        out.extend_from_slice(body);
    }
    out.extend_from_slice(&frames);
    progress(0.95);
    Ok((out, stats))
}

/// Reads a FLAC file whole: every frame's check sums, the number of samples and the MD5 against STREAMINFO.
/// Returns (samples, frames, the MD5 is right, variable block size).
pub fn verify(b: &[u8]) -> Result<(u64, u64, bool, bool), String> {
    let fl = open(b)?;
    let mut pos = fl.first;
    let mut pcm = Vec::new();
    let mut md5 = Md5::new();
    let mut scratch = Vec::new();
    let (mut samples, mut frames, mut variable) = (0u64, 0u64, false);
    while pos + 6 <= b.len() && b[pos] == 0xFF && b[pos + 1] & 0xFE == 0xF8 {
        let f = frame(b, pos, &fl.info, &mut pcm)?;
        let want = if f.variable { samples } else { frames };
        if f.number != want {
            return Err(format!("frame {frames} is numbered {} where {want} belongs", f.number));
        }
        variable |= f.variable;
        md5.samples(&pcm, 0, f.block as usize, fl.info.bps, &mut scratch);
        samples += f.block as u64;
        frames += 1;
        pos = f.end;
    }
    if fl.info.total != 0 && fl.info.total != samples {
        return Err(format!("STREAMINFO says {} samples, the frames hold {samples}", fl.info.total));
    }
    Ok((samples, frames, md5.finish() == fl.info.md5, variable))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn md5_known() {
        let mut m = Md5::new();
        m.update(b"The quick brown fox jumps over the lazy dog");
        assert_eq!(m.finish(), [0x9e, 0x10, 0x7d, 0x9d, 0x37, 0x2b, 0xb6, 0x82, 0x6b, 0xd8, 0x1d, 0x35, 0x42, 0xa4, 0x19, 0xd6]);
        assert_eq!(Md5::new().finish(), [0xd4, 0x1d, 0x8c, 0xd9, 0x8f, 0x00, 0xb2, 0x04, 0xe9, 0x80, 0x09, 0x98, 0xec, 0xf8, 0x42, 0x7e]);
    }

    #[test]
    fn numbers_round_trip() {
        for v in [0u64, 1, 127, 128, 2047, 2048, 65535, 65536, 0x1F_FFFF, 0x20_0000, 0x3FF_FFFF, 0x400_0000, 0x7FFF_FFFF, 0x8000_0000, 0xF_FFFF_FFFF] {
            let mut b = Vec::new();
            put_number(&mut b, v);
            assert_eq!(get_number(&b, 0), Some((v, b.len())), "{v}");
        }
    }

    #[test]
    fn new_frames_read_back() {
        let info = Info { rate: 48000, channels: 2, bps: 16, ..Default::default() };
        let mut seed = 12345u32;
        let mut rnd = move || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            (seed >> 16) as i32
        };
        for n in [1usize, 5, 16, 300, 4096, 5000] {
            let l: Vec<i32> = (0..n).map(|i| ((i as f64 * 0.05).sin() * 9000.0) as i32 + (rnd() % 64)).collect();
            let r: Vec<i32> = (0..n).map(|_| (rnd() % 65536) - 32768).collect();
            for (a, b) in [(l.clone(), r.clone()), (vec![7; n], l.clone())] {
                let bytes = encode_frame(&info, true, 123456789, &[a.clone(), b.clone()]);
                let mut pcm = Vec::new();
                let f = frame(&bytes, 0, &info, &mut pcm).expect("reads back");
                assert_eq!((f.end, f.block as usize, f.number, f.variable), (bytes.len(), n, 123456789, true));
                assert_eq!(pcm, vec![a, b]);
            }
        }
    }
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
#[cfg(test)]
mod s10_o4 {
    use super::*;
    fn song(junk_after: Option<usize>) -> Vec<u8> {
        let info = Info { rate: 48000, channels: 1, bps: 16, total: 40960, min_block: 4096, max_block: 4096, md5: [0; 16] };
        let mut b = b"fLaC".to_vec();
        b.extend_from_slice(&[0x80, 0, 0, 34]);
        b.extend_from_slice(&4096u16.to_be_bytes());
        b.extend_from_slice(&4096u16.to_be_bytes());
        b.extend_from_slice(&[0; 6]);
        let x: u64 = (48000u64 << 44) | (15u64 << 36) | 40960;
        b.extend_from_slice(&x.to_be_bytes());
        b.extend_from_slice(&[0; 16]);
        for i in 0..10u64 {
            let s: Vec<i32> = (0..4096).map(|k| ((i as i32 * 4096 + k) * 37) % 9000 - 4500).collect();
            b.extend_from_slice(&encode_frame(&info, false, i, &[s]));
            if junk_after == Some(i as usize) {
                b.extend_from_slice(&[0; 4]);
            }
        }
        b
    }
    #[test]
    fn o4_a_song_cut_short_is_not_called_saved() {
        let no = AtomicBool::new(false);
        let ok = cut(&song(None), 0, 40960, &no, &mut |_| {}).unwrap();
        assert_eq!(ok.1.samples, 40960);
        match cut(&song(Some(4)), 0, 40960, &no, &mut |_| {}) {
            Err(e) => println!("refused: {e}"),
            Ok((_, st)) => assert_eq!(st.samples, 40960, "half the song is gone and it says Ok"),
        }
    }
}

