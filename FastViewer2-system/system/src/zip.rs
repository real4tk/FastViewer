// Reads one file out of a release zip (stored or deflated, no zip64, no encryption): enough for FastViewer's own
// release zips, which are made by PowerShell's Compress-Archive / Python's zipfile. Every entry's CRC-32 is checked,
// and sizes are capped so a damaged or hostile zip can't fill the disk or memory.

use std::io::{Read, Seek, SeekFrom};

pub struct Entry {
    pub name: String,
    pub method: u16,
    pub crc: u32,
    pub packed: u64,
    pub size: u64,
    offset: u64,
}

pub struct Zip<R: Read + Seek> {
    r: R,
    pub entries: Vec<Entry>,
}

/// The biggest file we'll unpack (FastViewer's exe is ~2 MB; leave lots of room).
pub const MAX_UNPACKED: u64 = 256 * 1024 * 1024;

fn u16le(b: &[u8], i: usize) -> u16 {
    u16::from_le_bytes([b[i], b[i + 1]])
}
fn u32le(b: &[u8], i: usize) -> u32 {
    u32::from_le_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

impl<R: Read + Seek> Zip<R> {
    pub fn open(mut r: R) -> Result<Zip<R>, String> {
        let len = r.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
        if len < 22 {
            return Err("not a zip (too short)".into());
        }
        let tail = len.min(22 + 65535);
        r.seek(SeekFrom::Start(len - tail)).map_err(|e| e.to_string())?;
        let mut t = vec![0u8; tail as usize];
        r.read_exact(&mut t).map_err(|e| e.to_string())?;
        let eocd = (0..=t.len() - 22).rev().find(|&i| u32le(&t, i) == 0x0605_4b50).ok_or("not a zip (no end record)")?;
        let count = u16le(&t, eocd + 10) as usize;
        let cd_size = u32le(&t, eocd + 12) as u64;
        let cd_off = u32le(&t, eocd + 16) as u64;
        if cd_off == 0xFFFF_FFFF || count == 0xFFFF {
            return Err("zip64 isn't supported".into());
        }
        if cd_off + cd_size > len || cd_size > 16 * 1024 * 1024 {
            return Err("zip directory out of range".into());
        }
        r.seek(SeekFrom::Start(cd_off)).map_err(|e| e.to_string())?;
        let mut cd = vec![0u8; cd_size as usize];
        r.read_exact(&mut cd).map_err(|e| e.to_string())?;
        let mut entries = Vec::new();
        let mut i = 0usize;
        for _ in 0..count {
            if i + 46 > cd.len() || u32le(&cd, i) != 0x0201_4b50 {
                return Err("zip directory damaged".into());
            }
            let flags = u16le(&cd, i + 8);
            let method = u16le(&cd, i + 10);
            let crc = u32le(&cd, i + 16);
            let packed = u32le(&cd, i + 20) as u64;
            let size = u32le(&cd, i + 24) as u64;
            let nlen = u16le(&cd, i + 28) as usize;
            let xlen = u16le(&cd, i + 30) as usize;
            let clen = u16le(&cd, i + 32) as usize;
            let offset = u32le(&cd, i + 42) as u64;
            if i + 46 + nlen > cd.len() {
                return Err("zip directory damaged".into());
            }
            let raw = &cd[i + 46..i + 46 + nlen];
            // Bit 11: UTF-8 names. Otherwise CP437; FastViewer's names are ASCII either way.
            let name = if flags & 0x800 != 0 { String::from_utf8_lossy(raw).into_owned() } else { raw.iter().map(|&b| b as char).collect() };
            if flags & 0x1 != 0 {
                return Err("encrypted zip".into());
            }
            entries.push(Entry { name, method, crc, packed, size, offset });
            i += 46 + nlen + xlen + clen;
        }
        Ok(Zip { r, entries })
    }

    /// The entry whose file name (the part after the last / or \) is `name`, ignoring case.
    pub fn find(&self, name: &str) -> Option<usize> {
        self.entries.iter().position(|e| {
            let base = e.name.rsplit(['/', '\\']).next().unwrap_or(&e.name);
            base.eq_ignore_ascii_case(name)
        })
    }

    /// Unpacks entry `idx` into memory, checking its CRC-32 and size.
    pub fn read(&mut self, idx: usize) -> Result<Vec<u8>, String> {
        let (method, crc, packed, size, offset, name) = {
            let e = &self.entries[idx];
            (e.method, e.crc, e.packed, e.size, e.offset, e.name.clone())
        };
        if size > MAX_UNPACKED || packed > MAX_UNPACKED {
            return Err(format!("{name} is too large"));
        }
        self.r.seek(SeekFrom::Start(offset)).map_err(|e| e.to_string())?;
        let mut h = [0u8; 30];
        self.r.read_exact(&mut h).map_err(|_| format!("{name}: cut off"))?;
        if u32le(&h, 0) != 0x0403_4b50 {
            return Err(format!("{name}: damaged header"));
        }
        let skip = u16le(&h, 26) as i64 + u16le(&h, 28) as i64;
        self.r.seek(SeekFrom::Current(skip)).map_err(|e| e.to_string())?;
        let mut data = vec![0u8; packed as usize];
        self.r.read_exact(&mut data).map_err(|_| format!("{name}: cut off"))?;
        let out = match method {
            0 => data,
            8 => miniz_oxide::inflate::decompress_to_vec_with_limit(&data, size as usize)
                .map_err(|e| format!("{name}: can't unpack ({:?})", e.status))?,
            m => return Err(format!("{name}: packed in a way FastViewer can't read ({m})")),
        };
        if out.len() as u64 != size {
            return Err(format!("{name}: wrong size after unpacking"));
        }
        if crc32(&out) != crc {
            return Err(format!("{name}: checksum doesn't match"));
        }
        Ok(out)
    }
}

static CRC_TABLE: std::sync::OnceLock<[u32; 256]> = std::sync::OnceLock::new();

pub fn crc32(data: &[u8]) -> u32 {
    let t = CRC_TABLE.get_or_init(|| {
        let mut t = [0u32; 256];
        for (i, slot) in t.iter_mut().enumerate() {
            let mut c = i as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
            *slot = c;
        }
        t
    });
    let mut c = 0xFFFF_FFFFu32;
    for &b in data {
        c = t[((c ^ b as u32) & 0xFF) as usize] ^ (c >> 8);
    }
    c ^ 0xFFFF_FFFF
}

#[cfg(test)]
mod tests {
    #[test]
    fn crc() {
        assert_eq!(super::crc32(b"123456789"), 0xCBF4_3926);
    }
}
