// MP4 writer: the index first ("fast start": a browser or Discord can start playing before the whole file is
// there), then the samples, the tracks interleaved in half-second pieces. A sample's bytes come from a source
// file (copied as they are) or from memory (newly encoded).
use crate::mp4::Track;
use std::fs::File;
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

#[derive(Clone, Copy, Debug)]
pub enum Src {
    /// (which source file, where in it)
    File(usize, u64),
    /// where in the track's own `data`
    Mem(usize),
}

#[derive(Clone, Copy, Debug)]
pub struct OutSample {
    pub src: Src,
    pub size: u32,
    /// Ticks until the next sample.
    pub dur: u32,
    /// Composition time minus decode time, ticks.
    pub cts_off: i32,
    pub sync: bool,
    /// Sample entry, from 1.
    pub desc: u32,
    /// Real samples this stands for (PCM handled in pieces; else 1).
    pub n: u32,
}

#[derive(Clone, Debug)]
pub struct OutTrack {
    pub kind: [u8; 4],
    pub timescale: u32,
    pub entries: Vec<Vec<u8>>,
    pub samples: Vec<OutSample>,
    pub data: Vec<u8>,
    /// The edit: the media time (ticks) shown first, how long the track plays (seconds), and seconds of nothing
    /// before it.
    pub media_start: i64,
    pub play_secs: f64,
    pub delay_secs: f64,
    pub matrix: [i32; 9],
    pub tk_width: u32,
    pub tk_height: u32,
    pub volume: u16,
    pub lang: u16,
    pub alt_group: u16,
    pub handler_name: Vec<u8>,
    pub pcm_unit: u32,
    pub enabled: bool,
}

impl OutTrack {
    pub fn new(kind: [u8; 4], timescale: u32) -> OutTrack {
        OutTrack {
            kind,
            timescale: timescale.max(1),
            entries: Vec::new(),
            samples: Vec::new(),
            data: Vec::new(),
            media_start: 0,
            play_secs: 0.0,
            delay_secs: 0.0,
            matrix: [0x10000, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000],
            tk_width: 0,
            tk_height: 0,
            volume: if &kind == b"soun" { 0x100 } else { 0 },
            lang: 0x55C4, // "und"
            alt_group: 0,
            handler_name: if &kind == b"vide" { b"VideoHandler\0".to_vec() } else { b"SoundHandler\0".to_vec() },
            pcm_unit: 0,
            enabled: true,
        }
    }
    /// Starts from a source track's settings (entries, matrix, size, language...), without samples.
    pub fn like(t: &Track) -> OutTrack {
        let mut o = OutTrack::new(t.kind, t.timescale);
        o.entries = t.entries.clone();
        o.matrix = t.matrix;
        o.tk_width = t.tk_width;
        o.tk_height = t.tk_height;
        o.volume = t.volume;
        o.lang = t.lang;
        o.alt_group = t.alt_group;
        if !t.handler_name.is_empty() {
            o.handler_name = t.handler_name.clone();
        }
        o.pcm_unit = t.pcm_unit;
        o
    }
    pub fn push_mem(&mut self, bytes: &[u8], dur: u32, cts_off: i32, sync: bool, desc: u32) {
        let at = self.data.len();
        self.data.extend_from_slice(bytes);
        self.samples.push(OutSample { src: Src::Mem(at), size: bytes.len() as u32, dur, cts_off, sync, desc, n: 1 });
    }
    pub fn media_ticks(&self) -> u64 {
        self.samples.iter().map(|s| s.dur as u64).sum()
    }
    pub fn bytes(&self) -> u64 {
        self.samples.iter().map(|s| s.size as u64).sum()
    }
}

#[derive(Clone, Debug, Default)]
pub struct OutMovie {
    pub tracks: Vec<OutTrack>,
    /// "qt  " keeps QuickTime's own kinds of sample entries valid; anything else writes an ordinary MP4.
    pub brand: [u8; 4],
    pub extras: Vec<Vec<u8>>,
    /// Seconds since 1904 (0 = now).
    pub creation: u64,
    /// Sound only, named .m4a.
    pub m4a: bool,
}

const MOVIE_TS: u32 = 1000;

struct W(Vec<u8>);
impl W {
    fn u8(&mut self, v: u8) {
        self.0.push(v)
    }
    fn u16(&mut self, v: u16) {
        self.0.extend_from_slice(&v.to_be_bytes())
    }
    fn u32(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_be_bytes())
    }
    fn u64(&mut self, v: u64) {
        self.0.extend_from_slice(&v.to_be_bytes())
    }
    fn bytes(&mut self, b: &[u8]) {
        self.0.extend_from_slice(b)
    }
    fn zeros(&mut self, n: usize) {
        self.0.resize(self.0.len() + n, 0)
    }
    /// Opens a box; `end` closes it (fills in the size).
    fn begin(&mut self, t: &[u8; 4]) -> usize {
        let at = self.0.len();
        self.u32(0);
        self.bytes(t);
        at
    }
    fn end(&mut self, at: usize) {
        let size = (self.0.len() - at) as u32;
        self.0[at..at + 4].copy_from_slice(&size.to_be_bytes());
    }
}

/// One stretch of a track's samples stored together.
struct Chunk {
    track: usize,
    first: usize,
    count: usize,
    start: f64,
    bytes: u64,
    desc: u32,
    real: u32,
}

fn chunks(m: &OutMovie) -> Vec<Chunk> {
    let mut all = Vec::new();
    for (ti, t) in m.tracks.iter().enumerate() {
        let piece = (t.timescale as u64 / 2).max(1); // half a second
        let mut i = 0;
        let mut ticks = 0u64;
        while i < t.samples.len() {
            let mut c = Chunk { track: ti, first: i, count: 0, start: ticks as f64 / t.timescale as f64, bytes: 0, desc: t.samples[i].desc, real: 0 };
            let mut len = 0u64;
            while i < t.samples.len() && t.samples[i].desc == c.desc && (c.count == 0 || (len < piece && c.bytes < 4 << 20)) {
                let s = &t.samples[i];
                c.count += 1;
                c.bytes += s.size as u64;
                c.real += s.n.max(1);
                len += s.dur as u64;
                i += 1;
            }
            ticks += len;
            all.push(c);
        }
    }
    // by time; at the same moment the pictures first
    all.sort_by(|a, b| a.start.partial_cmp(&b.start).unwrap().then(a.track.cmp(&b.track)));
    all
}

fn ftyp(m: &OutMovie) -> Vec<u8> {
    let mut w = W(Vec::new());
    let b = w.begin(b"ftyp");
    if &m.brand == b"qt  " {
        w.bytes(b"qt  ");
        w.u32(0x200);
        w.bytes(b"qt  ");
    } else if m.m4a {
        w.bytes(b"M4A ");
        w.u32(0x200);
        w.bytes(b"M4A mp42isom");
    } else {
        w.bytes(b"isom");
        w.u32(0x200);
        w.bytes(b"isomiso2avc1mp41");
    }
    w.end(b);
    w.0
}

fn moov(m: &OutMovie, ch: &[Chunk], offsets: &[u64], big: bool) -> Vec<u8> {
    let mut w = W(Vec::with_capacity(1 << 16));
    let now = if m.creation > 0 {
        m.creation
    } else {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) + 2_082_844_800
    };
    let now32 = now.min(u32::MAX as u64) as u32;
    let track_secs = |t: &OutTrack| t.delay_secs + if t.play_secs > 0.0 { t.play_secs } else { t.media_ticks() as f64 / t.timescale as f64 };
    let total = m.tracks.iter().map(track_secs).fold(0.0f64, f64::max);
    let moov = w.begin(b"moov");
    {
        let b = w.begin(b"mvhd");
        w.u32(0);
        w.u32(now32);
        w.u32(now32);
        w.u32(MOVIE_TS);
        w.u32((total * MOVIE_TS as f64).round() as u32);
        w.u32(0x10000); // rate 1.0
        w.u16(0x100); // volume 1.0
        w.zeros(10);
        for v in [0x10000u32, 0, 0, 0, 0x10000, 0, 0, 0, 0x4000_0000] {
            w.u32(v);
        }
        w.zeros(24);
        w.u32(m.tracks.len() as u32 + 1);
        w.end(b);
    }
    for (ti, t) in m.tracks.iter().enumerate() {
        let trak = w.begin(b"trak");
        let secs = track_secs(t);
        {
            let b = w.begin(b"tkhd");
            w.u32(if t.enabled { 3 } else { 2 }); // enabled, in the movie
            w.u32(now32);
            w.u32(now32);
            w.u32(ti as u32 + 1);
            w.u32(0);
            w.u32((secs * MOVIE_TS as f64).round() as u32);
            w.zeros(8);
            w.u16(0); // layer
            w.u16(t.alt_group);
            w.u16(t.volume);
            w.u16(0);
            for v in t.matrix {
                w.u32(v as u32);
            }
            w.u32(t.tk_width);
            w.u32(t.tk_height);
            w.end(b);
        }
        {
            let e = w.begin(b"edts");
            let b = w.begin(b"elst");
            w.u32(0);
            w.u32(if t.delay_secs > 0.0005 { 2 } else { 1 });
            if t.delay_secs > 0.0005 {
                w.u32((t.delay_secs * MOVIE_TS as f64).round() as u32);
                w.u32(u32::MAX); // -1: nothing plays
                w.u32(0x10000);
            }
            w.u32(((secs - t.delay_secs) * MOVIE_TS as f64).round() as u32);
            w.u32(t.media_start as u32);
            w.u32(0x10000);
            w.end(b);
            w.end(e);
        }
        let mdia = w.begin(b"mdia");
        {
            let b = w.begin(b"mdhd");
            w.u32(0);
            w.u32(now32);
            w.u32(now32);
            w.u32(t.timescale);
            w.u32(t.media_ticks().min(u32::MAX as u64) as u32);
            w.u16(t.lang);
            w.u16(0);
            w.end(b);
            let b = w.begin(b"hdlr");
            w.u32(0);
            w.u32(0);
            w.bytes(&t.kind);
            w.zeros(12);
            w.bytes(&t.handler_name);
            if t.handler_name.last() != Some(&0) {
                w.u8(0);
            }
            w.end(b);
        }
        let minf = w.begin(b"minf");
        match &t.kind {
            b"vide" => {
                let b = w.begin(b"vmhd");
                w.u32(1);
                w.zeros(8);
                w.end(b);
            }
            b"soun" => {
                let b = w.begin(b"smhd");
                w.u32(0);
                w.u32(0);
                w.end(b);
            }
            _ => {
                let b = w.begin(b"nmhd");
                w.u32(0);
                w.end(b);
            }
        }
        {
            let d = w.begin(b"dinf");
            let r = w.begin(b"dref");
            w.u32(0);
            w.u32(1);
            let u = w.begin(b"url ");
            w.u32(1); // the samples are in this file
            w.end(u);
            w.end(r);
            w.end(d);
        }
        let stbl = w.begin(b"stbl");
        {
            let b = w.begin(b"stsd");
            w.u32(0);
            w.u32(t.entries.len() as u32);
            for e in &t.entries {
                w.bytes(e);
            }
            w.end(b);
        }
        {
            // stts: runs of equal lengths (PCM pieces: per real sample)
            let b = w.begin(b"stts");
            w.u32(0);
            let count_at = w.0.len();
            w.u32(0);
            let mut runs = 0u32;
            let mut run: Option<(u32, u32)> = None;
            for s in &t.samples {
                let n = s.n.max(1);
                let d = s.dur / n;
                match run {
                    Some((c, rd)) if rd == d => run = Some((c + n, rd)),
                    Some((c, rd)) => {
                        w.u32(c);
                        w.u32(rd);
                        runs += 1;
                        run = Some((n, d));
                    }
                    None => run = Some((n, d)),
                }
            }
            if let Some((c, rd)) = run {
                w.u32(c);
                w.u32(rd);
                runs += 1;
            }
            w.0[count_at..count_at + 4].copy_from_slice(&runs.to_be_bytes());
            w.end(b);
        }
        if t.samples.iter().any(|s| s.cts_off != 0) {
            let neg = t.samples.iter().any(|s| s.cts_off < 0);
            let b = w.begin(b"ctts");
            w.u32(if neg { 1 << 24 } else { 0 });
            let count_at = w.0.len();
            w.u32(0);
            let mut runs = 0u32;
            let mut run: Option<(u32, i32)> = None;
            for s in &t.samples {
                match run {
                    Some((c, o)) if o == s.cts_off => run = Some((c + 1, o)),
                    Some((c, o)) => {
                        w.u32(c);
                        w.u32(o as u32);
                        runs += 1;
                        run = Some((1, s.cts_off));
                    }
                    None => run = Some((1, s.cts_off)),
                }
            }
            if let Some((c, o)) = run {
                w.u32(c);
                w.u32(o as u32);
                runs += 1;
            }
            w.0[count_at..count_at + 4].copy_from_slice(&runs.to_be_bytes());
            w.end(b);
        }
        if &t.kind == b"vide" && t.samples.iter().any(|s| !s.sync) {
            let b = w.begin(b"stss");
            w.u32(0);
            w.u32(t.samples.iter().filter(|s| s.sync).count() as u32);
            for (i, s) in t.samples.iter().enumerate() {
                if s.sync {
                    w.u32(i as u32 + 1);
                }
            }
            w.end(b);
        }
        let mine: Vec<(usize, &Chunk)> = ch.iter().enumerate().filter(|(_, c)| c.track == ti).collect();
        {
            let b = w.begin(b"stsc");
            w.u32(0);
            let count_at = w.0.len();
            w.u32(0);
            let mut runs = 0u32;
            let mut last: Option<(u32, u32)> = None;
            for (k, (_, c)) in mine.iter().enumerate() {
                let per = if t.pcm_unit > 0 { c.real } else { c.count as u32 };
                if last != Some((per, c.desc)) {
                    w.u32(k as u32 + 1);
                    w.u32(per);
                    w.u32(c.desc);
                    runs += 1;
                    last = Some((per, c.desc));
                }
            }
            w.0[count_at..count_at + 4].copy_from_slice(&runs.to_be_bytes());
            w.end(b);
        }
        {
            let b = w.begin(b"stsz");
            w.u32(0);
            if t.pcm_unit > 0 {
                w.u32(t.pcm_unit);
                w.u32(t.samples.iter().map(|s| s.n.max(1)).sum());
            } else {
                w.u32(0);
                w.u32(t.samples.len() as u32);
                for s in &t.samples {
                    w.u32(s.size);
                }
            }
            w.end(b);
        }
        {
            let b = w.begin(if big { b"co64" } else { b"stco" });
            w.u32(0);
            w.u32(mine.len() as u32);
            for (k, _) in &mine {
                if big {
                    w.u64(offsets[*k]);
                } else {
                    w.u32(offsets[*k] as u32);
                }
            }
            w.end(b);
        }
        w.end(stbl);
        w.end(minf);
        w.end(mdia);
        w.end(trak);
    }
    for e in &m.extras {
        w.bytes(e);
    }
    w.end(moov);
    w.0
}

struct Plan {
    ftyp: Vec<u8>,
    moov: Vec<u8>,
    chunks: Vec<Chunk>,
    mdat_head: usize,
    total: u64,
}

fn plan(m: &OutMovie) -> Plan {
    let ch = chunks(m);
    let ftyp = ftyp(m);
    let data: u64 = ch.iter().map(|c| c.bytes).sum();
    let mut big = false;
    loop {
        let size = moov(m, &ch, &vec![0; ch.len()], big).len() as u64;
        let mdat_head = if data + 8 > u32::MAX as u64 { 16 } else { 8 };
        let base = ftyp.len() as u64 + size + mdat_head as u64;
        if !big && base + data > u32::MAX as u64 {
            big = true;
            continue;
        }
        let mut offsets = Vec::with_capacity(ch.len());
        let mut at = base;
        for c in &ch {
            offsets.push(at);
            at += c.bytes;
        }
        let mv = moov(m, &ch, &offsets, big);
        return Plan { ftyp, moov: mv, chunks: ch, mdat_head, total: at };
    }
}

/// How big the file will be, to the byte.
pub fn size_of(m: &OutMovie) -> u64 {
    plan(m).total
}

/// Writes the movie. `sources` are the files `Src::File` points into. Returns the bytes written.
pub fn write(path: &Path, m: &OutMovie, sources: &[&Path], progress: &mut dyn FnMut(f64), cancel: &AtomicBool) -> Result<u64, String> {
    let p = plan(m);
    let mut ins: Vec<File> = Vec::new();
    for s in sources {
        ins.push(File::open(s).map_err(|e| format!("the original can't be read ({e})"))?);
    }
    let out = File::create(path).map_err(|e| crate::plain_io("the new file can't be made", &e))?;
    let mut out = BufWriter::with_capacity(4 << 20, out);
    let io = |e: std::io::Error| crate::plain_io("writing the new file failed", &e);
    out.write_all(&p.ftyp).map_err(io)?;
    out.write_all(&p.moov).map_err(io)?;
    let data: u64 = p.chunks.iter().map(|c| c.bytes).sum();
    if p.mdat_head == 16 {
        out.write_all(&1u32.to_be_bytes()).map_err(io)?;
        out.write_all(b"mdat").map_err(io)?;
        out.write_all(&(data + 16).to_be_bytes()).map_err(io)?;
    } else {
        out.write_all(&((data + 8) as u32).to_be_bytes()).map_err(io)?;
        out.write_all(b"mdat").map_err(io)?;
    }
    let mut buf: Vec<u8> = Vec::new();
    let mut done = 0u64;
    let mut last_tick = 0u64;
    for c in &p.chunks {
        if cancel.load(Ordering::Relaxed) {
            return Err(crate::CANCELLED.into());
        }
        let t = &m.tracks[c.track];
        let mut i = c.first;
        let end = c.first + c.count;
        while i < end {
            let s = &t.samples[i];
            match s.src {
                Src::Mem(at) => {
                    out.write_all(&t.data[at..at + s.size as usize]).map_err(io)?;
                    i += 1;
                }
                Src::File(fi, off) => {
                    // samples that lie one after the other in the original: one read
                    let mut len = s.size as u64;
                    let mut j = i + 1;
                    while j < end {
                        match t.samples[j].src {
                            Src::File(f2, o2) if f2 == fi && o2 == off + len && len < 8 << 20 => {
                                len += t.samples[j].size as u64;
                                j += 1;
                            }
                            _ => break,
                        }
                    }
                    buf.resize(len as usize, 0);
                    let f = &mut ins[fi];
                    f.seek(SeekFrom::Start(off)).map_err(|e| crate::plain_io("reading the original failed", &e))?;
                    f.read_exact(&mut buf).map_err(|e| crate::plain_io("reading the original failed", &e))?;
                    out.write_all(&buf).map_err(io)?;
                    i = j;
                }
            }
        }
        done += c.bytes;
        if done - last_tick > 8 << 20 {
            last_tick = done;
            progress(done as f64 / data.max(1) as f64);
        }
    }
    out.flush().map_err(io)?;
    drop(out);
    progress(1.0);
    Ok(p.total)
}
