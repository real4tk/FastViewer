// HEVC bookkeeping for exact cuts without re-encoding the whole clip: the same idea as h264.rs. The pictures up to
// the first key frame are encoded anew (as HEVC, same bit depth and colours) and joined to the copied rest in ONE
// track whose description (hvcC) lists both sets of parameters: the new ones get numbers the original doesn't use.
//
// HEVC makes the renumbering simple: a slice names its picture parameter set in the first bits of its header, and
// the slice's data starts on a whole byte after the header. The new number is chosen so that its code is exactly
// 8 bits longer than the encoder's (0 -> 15, 1 -> 31...): everything behind it moves by one whole byte and stays
// valid as it is, whatever the rest of the header holds. Parameter sets themselves may be shifted by any number of
// bits (they end with a stop bit and padding).
use crate::h264::{BitW, Bits, copy_bits, escape, stop_bit, unescape};

pub fn nal_type(nal: &[u8]) -> u8 {
    nal.first().map(|b| (b >> 1) & 0x3F).unwrap_or(63)
}

/// A key picture (IDR, CRA, BLA): 16..=21.
pub fn is_irap(t: u8) -> bool {
    (16..=21).contains(&t)
}

/// The kind of the first picture NAL unit in a sample (None: no picture in it).
pub fn picture_type(sample: &[u8], len_size: usize) -> Option<u8> {
    crate::h264::nals(sample, len_size).iter().map(|n| nal_type(n)).find(|t| *t < 32)
}

#[derive(Clone, Debug, Default)]
pub struct HvcC {
    /// The 22 bytes before the lists (profile, level, chroma, bit depths...).
    pub head: Vec<u8>,
    pub len_size: usize,
    /// (the list's first byte: completeness + NAL type, its NAL units)
    pub arrays: Vec<(u8, Vec<Vec<u8>>)>,
}

impl HvcC {
    pub fn of(&self, kind: u8) -> Vec<&Vec<u8>> {
        self.arrays.iter().filter(|a| a.0 & 0x3F == kind).flat_map(|a| a.1.iter()).collect()
    }
    fn add(&mut self, kind: u8, nal: Vec<u8>) {
        match self.arrays.iter_mut().find(|a| a.0 & 0x3F == kind) {
            Some(a) => a.1.push(nal),
            None => {
                // VPS, SPS, PPS in that order, before anything else (SEI)
                let at = self.arrays.iter().position(|a| a.0 & 0x3F > kind).unwrap_or(self.arrays.len());
                self.arrays.insert(at, (0x80 | kind, vec![nal]));
            }
        }
    }
}

pub fn parse_hvcc(b: &[u8]) -> Option<HvcC> {
    if b.len() < 23 || b[0] != 1 {
        return None;
    }
    let mut h = HvcC { head: b[..22].to_vec(), len_size: (b[21] & 3) as usize + 1, arrays: Vec::new() };
    let mut i = 23;
    for _ in 0..b[22] {
        let kind = *b.get(i)?;
        let n = u16::from_be_bytes([*b.get(i + 1)?, *b.get(i + 2)?]) as usize;
        i += 3;
        let mut list = Vec::with_capacity(n);
        for _ in 0..n {
            let len = u16::from_be_bytes([*b.get(i)?, *b.get(i + 1)?]) as usize;
            i += 2;
            list.push(b.get(i..i + len)?.to_vec());
            i += len;
        }
        h.arrays.push((kind, list));
    }
    Some(h)
}

pub fn build_hvcc(h: &HvcC) -> Vec<u8> {
    let mut o = h.head.clone();
    o.push(h.arrays.len() as u8);
    for (kind, list) in &h.arrays {
        o.push(*kind);
        o.extend_from_slice(&(list.len() as u16).to_be_bytes());
        for n in list {
            o.extend_from_slice(&(n.len() as u16).to_be_bytes());
            o.extend_from_slice(n);
        }
    }
    o
}

/// Escape bytes put back as a NAL unit needs them (a payload that ends in a zero byte gets a final 03).
fn sealed(rbsp: &[u8]) -> Vec<u8> {
    let mut o = escape(rbsp);
    if o.last() == Some(&0) {
        o.push(3);
    }
    o
}

pub fn vps_id(nal: &[u8]) -> Option<u32> {
    let r = unescape(nal);
    r.get(2).map(|b| (b >> 4) as u32)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpsFacts {
    pub vps: u32,
    pub id: u32,
    pub chroma: u32,
    pub depth_luma: u32,
    pub depth_chroma: u32,
    pub width: u32,
    pub height: u32,
    /// Where the SPS's own number sits (bits, in the payload without escape bytes).
    id_at: usize,
    id_end: usize,
}

pub fn sps_facts(nal: &[u8]) -> Option<SpsFacts> {
    let r = unescape(nal);
    let mut b = Bits::new(&r);
    b.pos = 16;
    let vps = b.bits(4)?;
    let sub_layers = b.bits(3)? as usize;
    b.bit()?;
    b.pos += 96; // the general profile, tier and level
    if sub_layers > 0 {
        let mut present = Vec::new();
        for _ in 0..sub_layers {
            present.push((b.bit()?, b.bit()?));
        }
        b.pos += 2 * (8 - sub_layers);
        for (p, l) in present {
            b.pos += if p == 1 { 88 } else { 0 } + if l == 1 { 8 } else { 0 };
        }
    }
    let id_at = b.pos;
    let id = b.ue()?;
    let id_end = b.pos;
    let chroma = b.ue()?;
    if chroma == 3 {
        b.bit()?;
    }
    let width = b.ue()?;
    let height = b.ue()?;
    if b.bit()? == 1 {
        for _ in 0..4 {
            b.ue()?;
        }
    }
    let depth_luma = b.ue()? + 8;
    let depth_chroma = b.ue()? + 8;
    Some(SpsFacts { vps, id, chroma, depth_luma, depth_chroma, width, height, id_at, id_end })
}

/// The colour marks in an SPS (its "VUI"): where they sit and what they say.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Colour {
    pub full_range: bool,
    pub primaries: u8,
    pub transfer: u8,
    pub matrix: u8,
    /// Bit positions (payload without escape bytes) of the full-range flag and of the three bytes.
    range_at: usize,
    bytes_at: usize,
}

/// Walks an SPS up to its colour description. None: it has none, or it holds something this doesn't read.
pub fn sps_colour(nal: &[u8]) -> Option<Colour> {
    let f = sps_facts(nal)?;
    let r = unescape(nal);
    let mut b = Bits::new(&r);
    b.pos = 16 + 4;
    let sub_layers = b.bits(3)? as usize;
    // behind the SPS's number: sizes, window, bit depths (read once more to land behind them)
    b.pos = f.id_end;
    if b.ue()? == 3 {
        b.bit()?;
    }
    b.ue()?;
    b.ue()?;
    if b.bit()? == 1 {
        for _ in 0..4 {
            b.ue()?;
        }
    }
    b.ue()?;
    b.ue()?;
    let poc_bits = b.ue()? as usize + 4;
    let all = b.bit()? == 1;
    for _ in (if all { 0 } else { sub_layers })..=sub_layers {
        b.ue()?;
        b.ue()?;
        b.ue()?;
    }
    for _ in 0..6 {
        b.ue()?; // block and transform sizes and depths
    }
    if b.bit()? == 1 && b.bit()? == 1 {
        // scaling lists
        for size in 0..4usize {
            let mut matrix = 0;
            while matrix < 6 {
                if b.bit()? == 0 {
                    b.ue()?;
                } else {
                    let n = 64.min(1usize << (4 + (size << 1)));
                    if size > 1 {
                        b.se()?;
                    }
                    for _ in 0..n {
                        b.se()?;
                    }
                }
                matrix += if size == 3 { 3 } else { 1 };
            }
        }
    }
    b.bit()?; // amp
    b.bit()?; // sample adaptive offset
    if b.bit()? == 1 {
        b.bits(8)?;
        b.ue()?;
        b.ue()?;
        b.bit()?;
    }
    // the short-term reference picture sets
    let sets = b.ue()? as usize;
    if sets > 64 {
        return None;
    }
    let mut deltas: Vec<usize> = Vec::with_capacity(sets);
    for i in 0..sets {
        let predicted = i > 0 && b.bit()? == 1;
        if predicted {
            // (inside an SPS the set leaned on is always the one before)
            b.bit()?;
            b.ue()?;
            let from = deltas[i - 1];
            let mut n = 0;
            for _ in 0..=from {
                let used = b.bit()? == 1;
                let kept = if used { true } else { b.bit()? == 1 };
                if kept {
                    n += 1;
                }
            }
            deltas.push(n);
        } else {
            let neg = b.ue()? as usize;
            let pos = b.ue()? as usize;
            if neg + pos > 32 {
                return None;
            }
            for _ in 0..neg + pos {
                b.ue()?;
                b.bit()?;
            }
            deltas.push(neg + pos);
        }
    }
    if b.bit()? == 1 {
        let n = b.ue()? as usize;
        if n > 32 {
            return None;
        }
        for _ in 0..n {
            b.bits(poc_bits)?;
            b.bit()?;
        }
    }
    b.bit()?; // temporal motion vectors
    b.bit()?; // strong intra smoothing
    if b.bit()? == 0 {
        return None; // no VUI
    }
    if b.bit()? == 1 && b.bits(8)? == 255 {
        b.bits(16)?;
        b.bits(16)?;
    }
    if b.bit()? == 1 {
        b.bit()?;
    }
    if b.bit()? == 0 {
        return None; // no video signal type
    }
    b.bits(3)?;
    let range_at = b.pos;
    let full_range = b.bit()? == 1;
    if b.bit()? == 0 {
        return None; // no colour description
    }
    let bytes_at = b.pos;
    let (primaries, transfer, matrix) = (b.bits(8)? as u8, b.bits(8)? as u8, b.bits(8)? as u8);
    Some(Colour { full_range, primaries, transfer, matrix, range_at, bytes_at })
}

/// An SPS with its colour marks set (the same number of bits: nothing moves). None when it has no colour
/// description to set.
pub fn with_colour(nal: &[u8], full_range: bool, primaries: u8, transfer: u8, matrix: u8) -> Option<Vec<u8>> {
    let c = sps_colour(nal)?;
    let mut r = unescape(nal);
    let mut set = |at: usize, bits: usize, v: u32| {
        for k in 0..bits {
            let (byte, bit) = ((at + k) / 8, 7 - (at + k) % 8);
            r[byte] = (r[byte] & !(1 << bit)) | ((((v >> (bits - 1 - k)) & 1) as u8) << bit);
        }
    };
    set(c.range_at, 1, full_range as u32);
    set(c.bytes_at, 8, primaries as u32);
    set(c.bytes_at + 8, 8, transfer as u32);
    set(c.bytes_at + 16, 8, matrix as u32);
    Some(sealed(&r))
}

/// A PPS's (own number, its SPS's number).
pub fn pps_ids(nal: &[u8]) -> Option<(u32, u32)> {
    let r = unescape(nal);
    let mut b = Bits::new(&r);
    b.pos = 16;
    Some((b.ue()?, b.ue()?))
}

/// The PPS number a picture's slice uses, and how many bits its code takes.
pub fn slice_pps(nal: &[u8]) -> Option<(u32, usize)> {
    let r = unescape(&nal[..nal.len().min(24)]);
    let mut b = Bits::new(&r);
    b.pos = 16;
    b.bit()?;
    if is_irap(nal_type(nal)) || (22..=23).contains(&nal_type(nal)) {
        b.bit()?;
    }
    let at = b.pos;
    let id = b.ue()?;
    Some((id, b.pos - at))
}

fn ue_len(v: u32) -> usize {
    2 * (32 - (v + 1).leading_zeros() as usize) - 1
}

pub fn renumber_vps(nal: &[u8], id: u32) -> Option<Vec<u8>> {
    let mut r = unescape(nal);
    let b = r.get_mut(2)?;
    *b = ((id as u8) << 4) | (*b & 0x0F);
    Some(sealed(&r))
}

pub fn renumber_sps(nal: &[u8], vps: u32, id: u32) -> Option<Vec<u8>> {
    let f = sps_facts(nal)?;
    let mut r = unescape(nal);
    r[2] = ((vps as u8) << 4) | (r[2] & 0x0F);
    let stop = stop_bit(&r)?;
    if f.id_end > stop {
        return None;
    }
    let mut w = BitW::default();
    copy_bits(&mut w, &r, 0, f.id_at);
    w.ue(id);
    copy_bits(&mut w, &r, f.id_end, stop);
    w.trail();
    Some(sealed(&w.out))
}

pub fn renumber_pps(nal: &[u8], pps: u32, sps: u32) -> Option<Vec<u8>> {
    let r = unescape(nal);
    let stop = stop_bit(&r)?;
    let mut b = Bits::new(&r);
    b.pos = 16;
    b.ue()?;
    b.ue()?;
    let after = b.pos;
    if after > stop {
        return None;
    }
    let mut w = BitW::default();
    copy_bits(&mut w, &r, 0, 16);
    w.ue(pps);
    w.ue(sps);
    copy_bits(&mut w, &r, after, stop);
    w.trail();
    Some(sealed(&w.out))
}

/// A slice pointed at another PPS whose number's code is a whole number of bytes longer: the rest of the slice
/// moves by whole bytes, untouched.
pub fn renumber_slice(nal: &[u8], pps: u32) -> Option<Vec<u8>> {
    let r = unescape(nal);
    // (only a unit that survives taking the escape bytes out and putting them back is rewritten)
    if sealed(&r) != nal {
        return None;
    }
    let mut b = Bits::new(&r);
    b.pos = 16;
    b.bit()?;
    if is_irap(nal_type(nal)) || (22..=23).contains(&nal_type(nal)) {
        b.bit()?;
    }
    let at = b.pos;
    b.ue()?;
    let after = b.pos;
    let grown = ue_len(pps) as isize - (after - at) as isize;
    if grown < 0 || grown % 8 != 0 {
        return None;
    }
    let mut w = BitW::default();
    copy_bits(&mut w, &r, 0, at);
    w.ue(pps);
    copy_bits(&mut w, &r, after, r.len() * 8);
    Some(sealed(&w.out))
}

/// The encoder's own parameter sets: from its description, or from inside its first sample.
pub fn encoder_sets(hvcc: Option<&HvcC>, first_sample: &[u8], len_size: usize) -> (Vec<Vec<u8>>, Vec<Vec<u8>>, Vec<Vec<u8>>) {
    let (mut v, mut s, mut p): (Vec<Vec<u8>>, Vec<Vec<u8>>, Vec<Vec<u8>>) = (Vec::new(), Vec::new(), Vec::new());
    let mut put = |nal: &[u8]| {
        let list = match nal_type(nal) {
            32 => &mut v,
            33 => &mut s,
            34 => &mut p,
            _ => return,
        };
        if !list.iter().any(|x| x == nal) {
            list.push(nal.to_vec());
        }
    };
    if let Some(h) = hvcc {
        for (_, list) in &h.arrays {
            for n in list {
                put(n);
            }
        }
    }
    for n in crate::h264::nals(first_sample, len_size) {
        put(n);
    }
    (v, s, p)
}

/// Newly encoded samples made to live beside the original's. `used`: the VPS / SPS / PPS numbers taken (the
/// original's; the ones given out here are added). The samples are rewritten in place (parameter sets and extras
/// taken out, every slice pointed at the new PPS, lengths `out_len_size` bytes); returns the renumbered VPS, SPS, PPS.
pub fn adopt(sets: &(Vec<Vec<u8>>, Vec<Vec<u8>>, Vec<Vec<u8>>), enc_len_size: usize, samples: &mut [Vec<u8>], out_len_size: usize, used: &mut (Vec<u32>, Vec<u32>, Vec<u32>)) -> Result<(Vec<u8>, Vec<u8>, Vec<u8>), String> {
    let (v, s, p) = sets;
    if v.len() != 1 || s.len() != 1 || p.len() != 1 {
        return Err(format!("the encoder made {} VPS, {} SPS and {} PPS (one of each expected)", v.len(), s.len(), p.len()));
    }
    let v_from = vps_id(&v[0]).ok_or("the encoder's VPS can't be read")?;
    let sf = sps_facts(&s[0]).ok_or("the encoder's SPS can't be read")?;
    let (p_from, p_sps) = pps_ids(&p[0]).ok_or("the encoder's PPS can't be read")?;
    if sf.vps != v_from || p_sps != sf.id {
        return Err("the encoder's parameter sets don't point at each other".into());
    }
    let v_to = (0..16u32).find(|i| !used.0.contains(i)).ok_or("the original uses every VPS number")?;
    let s_to = (0..16u32).find(|i| !used.1.contains(i)).ok_or("the original uses every SPS number")?;
    // a PPS number whose code is 8 bits longer than the encoder's (see the top of the file)
    let want = ue_len(p_from) + 8;
    let p_to = (0..64u32).find(|i| ue_len(*i) == want && !used.2.contains(i)).ok_or("the original uses every PPS number that fits")?;
    let vps = renumber_vps(&v[0], v_to).ok_or("the encoder's VPS can't be renumbered")?;
    let sps = renumber_sps(&s[0], v_to, s_to).ok_or("the encoder's SPS can't be renumbered")?;
    let pps = renumber_pps(&p[0], p_to, s_to).ok_or("the encoder's PPS can't be renumbered")?;
    for smp in samples.iter_mut() {
        let mut out = Vec::with_capacity(smp.len() + 16);
        let mut pictures = 0;
        for nal in crate::h264::nals(smp, enc_len_size) {
            let t = nal_type(nal);
            if t >= 32 {
                continue; // parameter sets (now in the description), delimiters, extra information
            }
            if slice_pps(nal).map(|x| x.0) != Some(p_from) {
                return Err("a new picture uses a parameter set that isn't the encoder's".into());
            }
            let made = renumber_slice(nal, p_to).ok_or("a new picture's header can't be rewritten")?;
            out.extend_from_slice(&(made.len() as u32).to_be_bytes()[4 - out_len_size..]);
            out.extend_from_slice(&made);
            pictures += 1;
        }
        if pictures == 0 {
            return Err("the encoder wrote a sample without a picture".into());
        }
        *smp = out;
    }
    used.0.push(v_to);
    used.1.push(s_to);
    used.2.push(p_to);
    Ok((vps, sps, pps))
}

/// The description with the new sets added (`keep_original` false: only the new ones).
pub fn merged(orig: &HvcC, new: &[(Vec<u8>, Vec<u8>, Vec<u8>)], keep_original: bool, enc_level: u8) -> HvcC {
    let mut h = orig.clone();
    if !keep_original {
        h.arrays.retain(|a| !(32..=34).contains(&(a.0 & 0x3F)));
    }
    for (v, s, p) in new {
        h.add(32, v.clone());
        h.add(33, s.clone());
        h.add(34, p.clone());
    }
    if h.head.len() > 12 {
        h.head[12] = h.head[12].max(enc_level); // general_level_idc: the higher of the two
    }
    h
}

/// The numbers the original's sets use (VPS, SPS, PPS).
pub fn used_ids(h: &HvcC) -> (Vec<u32>, Vec<u32>, Vec<u32>) {
    (h.of(32).iter().filter_map(|n| vps_id(n)).collect(), h.of(33).iter().filter_map(|n| sps_facts(n).map(|f| f.id)).collect(), h.of(34).iter().filter_map(|n| pps_ids(n).map(|x| x.0)).collect())
}

/// Dolby Vision's data for one picture (a NAL unit of kind 62, "RPU"): does it stand alone, i.e. carry its own
/// sequence information and not say "as the picture before"? Only then can it move with its picture into another
/// place in the stream. None: not readable as one.
pub fn rpu_stands_alone(nal: &[u8]) -> Option<bool> {
    if nal_type(nal) != 62 || nal.len() < 8 {
        return None;
    }
    let r = unescape(&nal[..nal.len().min(48)]);
    let mut b = Bits::new(&r);
    b.pos = 16;
    if b.bits(8)? != 25 {
        return None; // rpu_nal_prefix
    }
    if b.bits(6)? != 2 {
        return None; // rpu_type
    }
    let format = b.bits(11)?;
    b.bits(4)?; // profile
    b.bits(4)?; // level
    if b.bit()? == 0 {
        return Some(false); // no sequence information of its own
    }
    b.bit()?; // chroma resampling filter
    if b.bits(2)? == 0 {
        b.ue()?; // coefficient_log2_denom
    }
    b.bits(2)?; // normalized
    b.bit()?; // base layer full range
    if format & 0x700 == 0 {
        b.ue()?;
        b.ue()?;
        b.ue()?; // bit depths
        b.bit()?;
        b.bits(3)?;
        b.bit()?;
        b.bit()?;
    }
    b.bit()?; // display metadata present
    Some(b.bit()? == 0) // use_prev_vdr_rpu_flag
}

/// An "end of sequence" NAL unit: the key picture after it starts afresh (needed in front of a copied CRA picture,
/// which otherwise counts as leaning on what came before).
pub const END_OF_SEQUENCE: [u8; 2] = [36 << 1, 1];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slice_moves_by_a_byte() {
        // NAL header (type 1), then: first slice 1, pps 0 ("1"), 6 more header bits, then data bytes
        let nal = vec![0x02, 0x01, 0b1110_1010, 0x00, 0x00, 0x03, 0x01, 0x55, 0x80];
        assert_eq!(slice_pps(&nal), Some((0, 1)));
        let out = renumber_slice(&nal, 15).unwrap();
        assert_eq!(slice_pps(&out), Some((15, 9)));
        // behind the number everything is the same, one byte later
        let (a, b) = (unescape(&nal), unescape(&out));
        assert_eq!(b.len(), a.len() + 1);
        assert_eq!(&b[4..], &a[3..]);
        assert_eq!(b[3] & 0x3F, a[2] & 0x3F);
        assert!(renumber_slice(&nal, 1).is_none());
    }

    #[test]
    fn pps_numbers() {
        // NAL header (type 34), pps 0, sps 0, then some bits and the stop bit
        let nal = vec![0x44, 0x01, 0b1101_0110, 0b1010_0000];
        let out = renumber_pps(&nal, 15, 3).unwrap();
        assert_eq!(pps_ids(&out), Some((15, 3)));
        let back = renumber_pps(&out, 0, 0).unwrap();
        assert_eq!(back, nal);
    }

    #[test]
    fn colour_marks() {
        // the SPS of an HDR test clip (1920x1080 shown, 10-bit, marked BT.2020 / HLG)
        let hex = "42010122200000030090000003000003007ba003c0801107cad965d29084645fd0c05a8489048200000300020000030078c00bbca20000f42400000302dc6c02";
        let nal: Vec<u8> = (0..hex.len() / 2).map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap()).collect();
        let f = sps_facts(&nal).unwrap();
        assert_eq!((f.width, f.height, f.depth_luma, f.chroma), (1920, 1088, 10, 1)); // (1080 lines shown: stored as 1088)
        let c = sps_colour(&nal).unwrap();
        assert_eq!((c.primaries, c.transfer, c.matrix, c.full_range), (9, 18, 9, false));
        let out = with_colour(&nal, true, 1, 16, 1).unwrap();
        let c2 = sps_colour(&out).unwrap();
        assert_eq!((c2.primaries, c2.transfer, c2.matrix, c2.full_range), (1, 16, 1, true));
        assert_eq!(with_colour(&out, false, 9, 18, 9).unwrap(), nal);
        // renumbered and back: the same bytes
        let moved = renumber_sps(&nal, 3, 5).unwrap();
        let f2 = sps_facts(&moved).unwrap();
        assert_eq!((f2.vps, f2.id, f2.width, f2.height), (3, 5, 1920, 1088));
        assert_eq!(sps_colour(&moved).map(|c| c.transfer), Some(18));
        assert_eq!(renumber_sps(&moved, f.vps, f.id).unwrap(), nal);
    }

    #[test]
    fn code_lengths() {
        assert_eq!((ue_len(0), ue_len(1), ue_len(2), ue_len(3), ue_len(6), ue_len(7), ue_len(15), ue_len(30), ue_len(31)), (1, 3, 3, 5, 5, 7, 9, 9, 11));
    }
}
