// H.264 bookkeeping for exact cuts without re-encoding the whole clip.
//
// A cut that doesn't start on a key frame needs its first pictures (up to the next key frame) encoded anew; the rest
// is copied as it is. Both parts live in ONE track: the new pictures use their own parameter sets (SPS / PPS), which
// get numbers the original doesn't use, and the track's description (avcC) lists both. That is plain, standard
// H.264 (one decoder configuration, several parameter sets), so every player handles it: no second sample
// description, no parameter sets hidden inside the samples.
//
// Renumbering a parameter set means rewriting one number near the start of each NAL unit. The numbers are
// variable-length (Exp-Golomb), so everything after them moves by a few bits. With CAVLC entropy coding the slice
// data can start at any bit, so the rest is simply shifted (the new pictures are encoded as Baseline for this:
// always CAVLC). CABAC slices would need the whole slice header understood; they are refused (`Err`).

pub struct Bits<'a> {
    b: &'a [u8],
    pub pos: usize,
}

impl<'a> Bits<'a> {
    pub fn new(b: &'a [u8]) -> Bits<'a> {
        Bits { b, pos: 0 }
    }
    pub fn left(&self) -> usize {
        self.b.len() * 8 - self.pos.min(self.b.len() * 8)
    }
    pub fn bit(&mut self) -> Option<u32> {
        let byte = *self.b.get(self.pos / 8)?;
        let v = (byte >> (7 - self.pos % 8)) & 1;
        self.pos += 1;
        Some(v as u32)
    }
    pub fn bits(&mut self, n: usize) -> Option<u32> {
        let mut v = 0u32;
        for _ in 0..n {
            v = (v << 1) | self.bit()?;
        }
        Some(v)
    }
    pub fn ue(&mut self) -> Option<u32> {
        let mut zeros = 0;
        while self.bit()? == 0 {
            zeros += 1;
            if zeros > 31 {
                return None;
            }
        }
        let rest = self.bits(zeros)?;
        Some((1u32 << zeros) - 1 + rest)
    }
    pub fn se(&mut self) -> Option<i32> {
        let k = self.ue()?;
        Some(if k % 2 == 1 { (k as i32 + 1) / 2 } else { -(k as i32 / 2) })
    }
}

#[derive(Default)]
pub struct BitW {
    pub out: Vec<u8>,
    cur: u8,
    n: u8,
}

impl BitW {
    pub fn bit(&mut self, v: u32) {
        self.cur = (self.cur << 1) | (v & 1) as u8;
        self.n += 1;
        if self.n == 8 {
            self.out.push(self.cur);
            self.cur = 0;
            self.n = 0;
        }
    }
    pub fn bits(&mut self, v: u32, n: usize) {
        for i in (0..n).rev() {
            self.bit(v >> i);
        }
    }
    pub fn ue(&mut self, v: u32) {
        let x = v as u64 + 1;
        let len = 64 - x.leading_zeros() as usize;
        for _ in 0..len - 1 {
            self.bit(0);
        }
        for i in (0..len).rev() {
            self.bit((x >> i) as u32);
        }
    }
    /// The stop bit and zeros up to a whole byte.
    pub fn trail(&mut self) {
        self.bit(1);
        while self.n != 0 {
            self.bit(0);
        }
    }
}

/// A NAL unit's payload without the "emulation prevention" bytes (00 00 03 -> 00 00).
pub fn unescape(nal: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(nal.len());
    let mut zeros = 0;
    for &b in nal {
        if zeros >= 2 && b == 3 {
            zeros = 0;
            continue;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        out.push(b);
    }
    out
}

/// Puts the emulation prevention bytes back.
pub fn escape(rbsp: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rbsp.len() + rbsp.len() / 64 + 4);
    let mut zeros = 0;
    for &b in rbsp {
        if zeros >= 2 && b <= 3 {
            out.push(3);
            zeros = 0;
        }
        zeros = if b == 0 { zeros + 1 } else { 0 };
        out.push(b);
    }
    out
}

/// Where the data ends: the bit position of the stop bit (the last 1 bit).
pub(crate) fn stop_bit(rbsp: &[u8]) -> Option<usize> {
    let mut i = rbsp.len();
    while i > 0 {
        let b = rbsp[i - 1];
        if b != 0 {
            return Some((i - 1) * 8 + 7 - b.trailing_zeros() as usize);
        }
        i -= 1;
    }
    None
}

/// Copies bits [from, to) of `src`.
pub(crate) fn copy_bits(w: &mut BitW, src: &[u8], from: usize, to: usize) {
    let mut p = from;
    // bit by bit up to a byte boundary of the source, then whole bytes when the writer is aligned too
    while p < to {
        if p % 8 == 0 && w.n == 0 && to - p >= 8 {
            let n = (to - p) / 8;
            w.out.extend_from_slice(&src[p / 8..p / 8 + n]);
            p += n * 8;
            continue;
        }
        if p % 8 == 0 && to - p >= 8 {
            // the writer is off by w.n bits: a byte at a time
            w.bits(src[p / 8] as u32, 8);
            p += 8;
            continue;
        }
        w.bit(((src[p / 8] >> (7 - p % 8)) & 1) as u32);
        p += 1;
    }
}

pub fn nal_type(nal: &[u8]) -> u8 {
    nal.first().map(|b| b & 0x1F).unwrap_or(0)
}

/// The NAL units of a length-prefixed sample.
pub fn nals(sample: &[u8], len_size: usize) -> Vec<&[u8]> {
    let mut out = Vec::new();
    let mut i = 0;
    while i + len_size <= sample.len() {
        let mut n = 0usize;
        for k in 0..len_size {
            n = (n << 8) | sample[i + k] as usize;
        }
        i += len_size;
        if n == 0 || i + n > sample.len() {
            break;
        }
        out.push(&sample[i..i + n]);
        i += n;
    }
    out
}

/// A sample with an IDR picture (a real key frame: nothing after it needs anything before it).
pub fn is_idr(sample: &[u8], len_size: usize) -> bool {
    nals(sample, len_size).iter().any(|n| nal_type(n) == 5)
}

#[derive(Clone, Debug, Default)]
pub struct AvcC {
    pub profile: u8,
    pub compat: u8,
    pub level: u8,
    pub len_size: usize,
    pub sps: Vec<Vec<u8>>,
    pub pps: Vec<Vec<u8>>,
    /// What follows the PPS list (High profiles: chroma format, bit depths, SPS extensions).
    pub tail: Vec<u8>,
}

pub fn parse_avcc(b: &[u8]) -> Option<AvcC> {
    if b.len() < 7 || b[0] != 1 {
        return None;
    }
    let mut a = AvcC { profile: b[1], compat: b[2], level: b[3], len_size: (b[4] & 3) as usize + 1, ..Default::default() };
    let mut i = 5;
    let ns = (b[i] & 0x1F) as usize;
    i += 1;
    for _ in 0..ns {
        let n = u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?]) as usize;
        i += 2;
        a.sps.push(b.get(i..i + n)?.to_vec());
        i += n;
    }
    let np = *b.get(i)? as usize;
    i += 1;
    for _ in 0..np {
        let n = u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?]) as usize;
        i += 2;
        a.pps.push(b.get(i..i + n)?.to_vec());
        i += n;
    }
    a.tail = b[i..].to_vec();
    Some(a)
}

pub fn build_avcc(a: &AvcC) -> Vec<u8> {
    let mut o = vec![1, a.profile, a.compat, a.level, 0xFC | (a.len_size as u8 - 1), 0xE0 | a.sps.len() as u8];
    for s in &a.sps {
        o.extend_from_slice(&(s.len() as u16).to_be_bytes());
        o.extend_from_slice(s);
    }
    o.push(a.pps.len() as u8);
    for p in &a.pps {
        o.extend_from_slice(&(p.len() as u16).to_be_bytes());
        o.extend_from_slice(p);
    }
    o.extend_from_slice(&a.tail);
    o
}

/// An SPS's number.
pub fn sps_id(nal: &[u8]) -> Option<u32> {
    let r = unescape(nal);
    let mut b = Bits::new(&r);
    b.pos = 8 + 24; // NAL header, profile, constraints, level
    b.ue()
}

/// A PPS's (own number, its SPS's number, CABAC?).
pub fn pps_ids(nal: &[u8]) -> Option<(u32, u32, bool)> {
    let r = unescape(nal);
    let mut b = Bits::new(&r);
    b.pos = 8;
    let p = b.ue()?;
    let s = b.ue()?;
    let cabac = b.bit()? == 1;
    Some((p, s, cabac))
}

/// The PPS number a slice (NAL type 1 or 5) uses.
pub fn slice_pps(nal: &[u8]) -> Option<u32> {
    // the first bytes are enough (three small numbers), but the escape bytes must go first
    let head = &nal[..nal.len().min(32)];
    let r = unescape(head);
    let mut b = Bits::new(&r);
    b.pos = 8;
    b.ue()?; // first_mb_in_slice
    b.ue()?; // slice_type
    b.ue()
}

/// Rewrites one Exp-Golomb number of a NAL unit: the one that starts after `skip_ue` such numbers from bit `start`
/// (bits counted in the payload without escape bytes). Everything after it is shifted; the stop bit and the
/// padding are made again. Only right for data that may start at any bit (parameter sets, CAVLC slices).
fn rewrite_ue(nal: &[u8], start: usize, skip_ue: usize, value: u32) -> Option<Vec<u8>> {
    let r = unescape(nal);
    let stop = stop_bit(&r)?;
    let mut b = Bits::new(&r);
    b.pos = start;
    for _ in 0..skip_ue {
        b.ue()?;
    }
    let at = b.pos;
    b.ue()?;
    let after = b.pos;
    if after > stop {
        return None;
    }
    let mut w = BitW::default();
    copy_bits(&mut w, &r, 0, at);
    w.ue(value);
    copy_bits(&mut w, &r, after, stop);
    w.trail();
    Some(escape(&w.out))
}

pub fn renumber_sps(nal: &[u8], id: u32) -> Option<Vec<u8>> {
    rewrite_ue(nal, 8 + 24, 0, id)
}

pub fn renumber_pps(nal: &[u8], pps: u32, sps: u32) -> Option<Vec<u8>> {
    let once = rewrite_ue(nal, 8, 0, pps)?;
    rewrite_ue(&once, 8, 1, sps)
}

/// A CAVLC slice pointed at another PPS.
pub fn renumber_slice(nal: &[u8], pps: u32) -> Option<Vec<u8>> {
    rewrite_ue(nal, 8, 2, pps)
}

/// Newly encoded samples made to live beside the original's: their parameter sets renumbered to `sps_to` /
/// `pps_to`, the copies inside the samples dropped (they go into the track's description). Returns the renumbered
/// SPS and PPS and rewrites `samples` in place. Err (in plain words) when the encoder didn't keep to one SPS, one
/// PPS and CAVLC.
pub fn adopt(enc: &AvcC, samples: &mut [Vec<u8>], out_len_size: usize, sps_to: u32, pps_to: u32) -> Result<(Vec<u8>, Vec<u8>), String> {
    if enc.sps.len() != 1 || enc.pps.len() != 1 {
        return Err(format!("the encoder made {} SPS and {} PPS (one of each expected)", enc.sps.len(), enc.pps.len()));
    }
    let (p_from, s_from, cabac) = pps_ids(&enc.pps[0]).ok_or("the encoder's PPS can't be read")?;
    if cabac {
        return Err("the encoder used CABAC although Baseline was asked".into());
    }
    if sps_id(&enc.sps[0]) != Some(s_from) {
        return Err("the encoder's PPS points at another SPS".into());
    }
    let sps = renumber_sps(&enc.sps[0], sps_to).ok_or("the encoder's SPS can't be renumbered")?;
    let pps = renumber_pps(&enc.pps[0], pps_to, sps_to).ok_or("the encoder's PPS can't be renumbered")?;
    for s in samples.iter_mut() {
        let mut out = Vec::with_capacity(s.len() + 16);
        for nal in nals(s, enc.len_size) {
            let made;
            let bytes: &[u8] = match nal_type(nal) {
                1 | 5 => {
                    if slice_pps(nal) != Some(p_from) {
                        return Err("a new picture uses a parameter set that isn't the encoder's".into());
                    }
                    made = renumber_slice(nal, pps_to).ok_or("a new picture's header can't be rewritten")?;
                    &made
                }
                7 | 8 | 9 => continue, // parameter sets (now in the description) and access unit delimiters
                2..=4 => return Err("the encoder used data partitioning".into()),
                _ => nal,
            };
            let n = bytes.len() as u32;
            out.extend_from_slice(&n.to_be_bytes()[4 - out_len_size..]);
            out.extend_from_slice(bytes);
        }
        *s = out;
    }
    Ok((sps, pps))
}

/// The smallest SPS and PPS numbers the original doesn't use.
pub fn free_ids(orig: &AvcC, seen_sps: &[u32], seen_pps: &[u32]) -> Option<(u32, u32)> {
    let mut sps: Vec<u32> = orig.sps.iter().filter_map(|s| sps_id(s)).collect();
    sps.extend_from_slice(seen_sps);
    let mut pps: Vec<u32> = orig.pps.iter().filter_map(|p| pps_ids(p).map(|x| x.0)).collect();
    pps.extend_from_slice(seen_pps);
    let s = (0..32u32).find(|i| !sps.contains(i))?;
    let p = (0..256u32).find(|i| !pps.contains(i))?;
    Some((s, p))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ue_round_trip() {
        for v in [0u32, 1, 2, 3, 7, 8, 30, 31, 255, 256, 1000, 65535] {
            let mut w = BitW::default();
            w.bits(0b101, 3);
            w.ue(v);
            w.trail();
            let mut b = Bits::new(&w.out);
            assert_eq!(b.bits(3), Some(0b101));
            assert_eq!(b.ue(), Some(v));
        }
    }

    #[test]
    fn escape_round_trip() {
        let raw = [0x65u8, 0, 0, 1, 0, 0, 0, 3, 0, 0, 2, 9, 0, 0];
        let e = escape(&raw);
        assert!(!e.windows(3).any(|w| w[0] == 0 && w[1] == 0 && w[2] <= 2));
        assert_eq!(unescape(&e), raw);
    }

    #[test]
    fn rewrite_keeps_the_rest() {
        // header byte, then ue(5) ue(2) ue(0), then 37 bits of payload, stop bit
        let mut w = BitW::default();
        w.bits(0x65, 8);
        w.ue(5);
        w.ue(2);
        w.ue(0);
        let payload: Vec<u32> = (0..37).map(|i| (i * 7 % 3 == 0) as u32).collect();
        for &p in &payload {
            w.bit(p);
        }
        w.trail();
        let nal = escape(&w.out);
        assert_eq!(slice_pps(&nal), Some(0));
        for to in [1u32, 2, 9, 200] {
            let made = renumber_slice(&nal, to).unwrap();
            assert_eq!(slice_pps(&made), Some(to));
            let r = unescape(&made);
            let mut b = Bits::new(&r);
            b.pos = 8;
            assert_eq!(b.ue(), Some(5));
            assert_eq!(b.ue(), Some(2));
            assert_eq!(b.ue(), Some(to));
            for &p in &payload {
                assert_eq!(b.bit(), Some(p));
            }
            assert_eq!(b.bit(), Some(1));
            assert_eq!(stop_bit(&r), Some(b.pos - 1));
        }
    }
}
