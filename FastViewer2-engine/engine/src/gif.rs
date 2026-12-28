// Animated GIFs (port of 1.x's Gif.cs and Share.cs RunGif): the part of a video between two times, the long side
// 320 / 480 / 640, about 15 pictures a second. Two passes over the part: the first picks the 255 colours that fit
// all its pictures best (median cut), the second writes each picture with them (LZW), storing only the box around
// what changed since the picture before, unchanged pixels inside it see-through.
use crate::video::{self, FrameJob, Pace, PixelSink};
use crate::{Error, Progress};
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;

#[derive(Clone, Debug)]
pub struct GifJob {
    pub src: PathBuf,
    pub dst: PathBuf,
    pub from: Option<f64>,
    pub to: Option<f64>,
    /// The long side in pixels (320, 480, 640).
    pub long_side: u32,
    /// Pictures a second, about (15).
    pub fps: f64,
    pub turn: u32,
    pub crop: Option<[f64; 4]>,
    pub speed: f64,
}

impl GifJob {
    pub fn new(src: impl Into<PathBuf>, dst: impl Into<PathBuf>, long_side: u32) -> GifJob {
        GifJob { src: src.into(), dst: dst.into(), from: None, to: None, long_side, fps: 15.0, turn: 0, crop: None, speed: 1.0 }
    }
}

#[derive(Clone, Debug, Default)]
pub struct GifOutcome {
    pub path: PathBuf,
    pub bytes: u64,
    pub width: u32,
    pub height: u32,
    pub frames: u32,
    pub seconds: f64,
    pub took: f64,
}

pub struct Colours {
    count: Vec<u32>,
    sum_r: Vec<u64>,
    sum_g: Vec<u64>,
    sum_b: Vec<u64>,
    pub palette: [u8; 768],
    pub nearest: Vec<u8>,
}

struct BoxOf {
    start: usize,
    len: usize,
    axis: usize,
    spread: f64,
    count: u64,
}

impl Colours {
    pub fn new() -> Colours {
        Colours { count: vec![0; 32768], sum_r: vec![0; 32768], sum_g: vec![0; 32768], sum_b: vec![0; 32768], palette: [0; 768], nearest: vec![0; 32768] }
    }

    pub fn add(&mut self, px: &[u32]) {
        for &p in px {
            let (r, g, b) = ((p >> 16) & 255, (p >> 8) & 255, p & 255);
            let bin = ((r >> 3) << 10 | (g >> 3) << 5 | (b >> 3)) as usize;
            self.count[bin] += 1;
            self.sum_r[bin] += r as u64;
            self.sum_g[bin] += g as u64;
            self.sum_b[bin] += b as u64;
        }
    }

    /// How far a box's colours lie apart, along the direction they spread most (green counts most to the eye).
    fn measure(&self, all: &[usize], start: usize, len: usize) -> BoxOf {
        let mut b = BoxOf { start, len, axis: 0, spread: 0.0, count: 0 };
        let mut n = 0.0f64;
        let mut s = [0.0f64; 3];
        let mut s2 = [0.0f64; 3];
        for &bin in &all[start..start + len] {
            let c = self.count[bin] as f64;
            n += c;
            for a in 0..3 {
                let v = ((bin >> (10 - 5 * a)) & 31) as f64;
                s[a] += c * v;
                s2[a] += c * v * v;
            }
        }
        b.count = n as u64;
        for a in 0..3 {
            let spread = (s2[a] - s[a] * s[a] / n.max(1.0)) * [0.6, 1.0, 0.35][a];
            if spread > b.spread {
                b.spread = spread;
                b.axis = a;
            }
        }
        b
    }

    /// Median cut: the box of colours that is spread out most is cut in two halves with as many pixels each, until
    /// there are 255 boxes; each box becomes its average colour.
    pub fn build(&mut self) {
        let mut all: Vec<usize> = (0..32768).filter(|i| self.count[*i] > 0).collect();
        let mut boxes: Vec<BoxOf> = Vec::new();
        if !all.is_empty() {
            boxes.push(self.measure(&all, 0, all.len()));
        }
        while boxes.len() < 255 {
            let mut best: Option<usize> = None;
            for (i, b) in boxes.iter().enumerate() {
                if b.len > 1 && best.map(|j| b.spread > boxes[j].spread).unwrap_or(true) {
                    best = Some(i);
                }
            }
            let Some(bi) = best else { break };
            let b = boxes.remove(bi);
            let shift = 10 - 5 * b.axis;
            all[b.start..b.start + b.len].sort_by_key(|x| (x >> shift) & 31);
            let mut run = 0u64;
            let mut cut = b.start + 1;
            for i in b.start..b.start + b.len - 1 {
                run += self.count[all[i]] as u64;
                cut = i + 1;
                if run >= b.count / 2 {
                    break;
                }
            }
            boxes.push(self.measure(&all, b.start, cut - b.start));
            boxes.push(self.measure(&all, cut, b.start + b.len - cut));
        }
        let colours = boxes.len().max(1);
        for (k, b) in boxes.iter().enumerate() {
            let (mut n, mut r, mut g, mut bl) = (0u64, 0u64, 0u64, 0u64);
            for &bin in &all[b.start..b.start + b.len] {
                n += self.count[bin] as u64;
                r += self.sum_r[bin];
                g += self.sum_g[bin];
                bl += self.sum_b[bin];
            }
            let n = n.max(1);
            self.palette[k * 3] = (r / n) as u8;
            self.palette[k * 3 + 1] = (g / n) as u8;
            self.palette[k * 3 + 2] = (bl / n) as u8;
        }
        for bin in 0..32768usize {
            let (r, g, b) = if self.count[bin] > 0 {
                let c = self.count[bin] as u64;
                ((self.sum_r[bin] / c) as i32, (self.sum_g[bin] / c) as i32, (self.sum_b[bin] / c) as i32)
            } else {
                ((((bin >> 10) & 31) * 8 + 4) as i32, (((bin >> 5) & 31) * 8 + 4) as i32, ((bin & 31) * 8 + 4) as i32)
            };
            let (mut nearest, mut least) = (0usize, i32::MAX);
            for k in 0..colours {
                let (dr, dg, db) = (r - self.palette[k * 3] as i32, g - self.palette[k * 3 + 1] as i32, b - self.palette[k * 3 + 2] as i32);
                let d = 2 * dr * dr + 4 * dg * dg + db * db;
                if d < least {
                    least = d;
                    nearest = k;
                }
            }
            self.nearest[bin] = nearest as u8;
        }
    }
}

const SEE_THROUGH: u8 = 255;
// A fixed fine pattern of small brightness shifts, so smooth areas don't show bands. The same in every picture, so
// things that stand still stay exactly the same and pack small.
const PATTERN: [i32; 16] = [-4, 0, -3, 1, 2, -2, 3, -1, -2, 2, -3, 1, 4, 0, 3, -1];
const HASH: usize = 9973;

pub struct Writer<W: Write> {
    file: W,
    w: usize,
    h: usize,
    shown: Option<Vec<u8>>,
    waiting: Option<Vec<u8>>,
    wait: (usize, usize, usize, usize),
    wait_time: f64,
    last_delay: i64,
    pub frames: u32,
    keys: Vec<u32>,
    values: Vec<u16>,
    block: Vec<u8>,
    bit_buffer: u32,
    bit_count: u32,
    err: Option<std::io::Error>,
}

impl<W: Write> Writer<W> {
    pub fn new(file: W, w: u32, h: u32, colours: &Colours) -> Writer<W> {
        let mut g = Writer { file, w: w as usize, h: h as usize, shown: None, waiting: None, wait: (0, 0, 0, 0), wait_time: 0.0, last_delay: 7, frames: 0, keys: vec![0; HASH], values: vec![0; HASH], block: Vec::with_capacity(255), bit_buffer: 0, bit_count: 0, err: None };
        g.put(b"GIF89a");
        g.word(w as usize);
        g.word(h as usize);
        g.put(&[0xF7, 0, 0]); // one palette of 256 colours for all pictures
        let pal = colours.palette;
        g.put(&pal);
        g.put(&[0x21, 0xFF, 0x0B, 0x4E, 0x45, 0x54, 0x53, 0x43, 0x41, 0x50, 0x45, 0x32, 0x2E, 0x30, 3, 1, 0, 0, 0]); // plays over and over
        g
    }

    fn put(&mut self, b: &[u8]) {
        if self.err.is_none() {
            if let Err(e) = self.file.write_all(b) {
                self.err = Some(e);
            }
        }
    }
    fn word(&mut self, v: usize) {
        self.put(&[v as u8, (v >> 8) as u8]);
    }

    /// The next picture (0xAARRGGBB pixels) and when it appears, in seconds from the start.
    pub fn add(&mut self, px: &[u32], time: f64, colours: &Colours) {
        let (w, h) = (self.w, self.h);
        let mut now = vec![0u8; w * h];
        let mut i = 0;
        for y in 0..h {
            for x in 0..w {
                let p = px[i];
                let d = PATTERN[(y & 3) * 4 + (x & 3)];
                let r = (((p >> 16) & 255) as i32 + d).clamp(0, 255);
                let g = (((p >> 8) & 255) as i32 + d).clamp(0, 255);
                let b = ((p & 255) as i32 + d).clamp(0, 255);
                now[i] = colours.nearest[((r >> 3) << 10 | (g >> 3) << 5 | (b >> 3)) as usize];
                i += 1;
            }
        }
        if self.waiting.is_some() {
            self.write_waiting(Some(time));
        }
        match &self.shown {
            None => {
                self.wait = (0, 0, w, h);
                self.waiting = Some(now.clone());
            }
            Some(shown) => {
                // only the box around what changed; inside it, pixels that stayed the same are see-through
                let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0usize, 0usize);
                let mut any = false;
                for y in 0..h {
                    let row = y * w;
                    for x in 0..w {
                        if now[row + x] != shown[row + x] {
                            any = true;
                            x0 = x0.min(x);
                            x1 = x1.max(x);
                            y0 = y0.min(y);
                            y1 = y;
                        }
                    }
                }
                if !any {
                    (x0, y0, x1, y1) = (0, 0, 0, 0); // nothing changed: one see-through pixel keeps the timing
                }
                let (ww, wh) = (x1 - x0 + 1, y1 - y0 + 1);
                let mut part = vec![0u8; ww * wh];
                for y in 0..wh {
                    let from = (y0 + y) * w + x0;
                    for x in 0..ww {
                        part[y * ww + x] = if now[from + x] == shown[from + x] { SEE_THROUGH } else { now[from + x] };
                    }
                }
                self.wait = (x0, y0, ww, wh);
                self.waiting = Some(part);
            }
        }
        self.shown = Some(now);
        self.wait_time = time;
    }

    pub fn finish(mut self) -> std::io::Result<W> {
        if self.waiting.is_some() {
            self.write_waiting(None);
        }
        self.put(&[0x3B]);
        if let Some(e) = self.err.take() {
            return Err(e);
        }
        self.file.flush()?;
        Ok(self.file)
    }

    fn write_waiting(&mut self, next: Option<f64>) {
        // GIF times are hundredths of a second: rounded per picture from the real times, so they add up right
        let mut delay = match next {
            Some(t) => (t * 100.0).round() as i64 - (self.wait_time * 100.0).round() as i64,
            None => self.last_delay,
        };
        delay = delay.clamp(2, 6000); // (browsers play anything under 2 slowly)
        self.last_delay = delay;
        let first = self.frames == 0;
        self.put(&[0x21, 0xF9, 4, if first { 0x04 } else { 0x05 }]); // stays on screen; later pictures have see-through pixels
        self.word(delay as usize);
        self.put(&[SEE_THROUGH, 0, 0x2C]);
        let (x, y, w, h) = self.wait;
        self.word(x);
        self.word(y);
        self.word(w);
        self.word(h);
        self.put(&[0]);
        let data = self.waiting.take().unwrap();
        self.pack(&data);
        self.frames += 1;
    }

    fn emit(&mut self, code: u32, size: u32) {
        self.bit_buffer |= code << self.bit_count;
        self.bit_count += size;
        while self.bit_count >= 8 {
            self.block.push(self.bit_buffer as u8);
            self.bit_buffer >>= 8;
            self.bit_count -= 8;
            if self.block.len() == 255 {
                let b = std::mem::take(&mut self.block);
                self.put(&[255]);
                self.put(&b);
                self.block = b;
                self.block.clear();
            }
        }
    }

    /// GIF's own packing (LZW): runs of pixels seen before are stored as one number of 9 to 12 bits.
    fn pack(&mut self, data: &[u8]) {
        self.put(&[8]);
        self.keys.iter_mut().for_each(|k| *k = 0);
        let (mut size, mut next, mut max) = (9u32, 258u32, 511u32);
        self.emit(256, size); // "start afresh"
        let mut prefix = data[0] as u32;
        for &c in &data[1..] {
            let c = c as u32;
            let key = (prefix << 8 | c) + 1;
            let mut slot = (key.wrapping_mul(2654435761) % HASH as u32) as usize;
            while self.keys[slot] != 0 && self.keys[slot] != key {
                slot += 1;
                if slot == HASH {
                    slot = 0;
                }
            }
            if self.keys[slot] == key {
                prefix = self.values[slot] as u32;
                continue;
            }
            self.emit(prefix, size);
            if next > max {
                size += 1;
                max = if size == 12 { 4096 } else { (1 << size) - 1 };
            }
            if next < 4096 {
                self.keys[slot] = key;
                self.values[slot] = next as u16;
                next += 1;
            } else {
                self.emit(256, size);
                self.keys.iter_mut().for_each(|k| *k = 0);
                size = 9;
                next = 258;
                max = 511;
            }
            prefix = c;
        }
        self.emit(prefix, size);
        if next > max && size < 12 {
            size += 1;
        }
        self.emit(257, size); // "the end"
        if self.bit_count > 0 {
            self.block.push(self.bit_buffer as u8);
        }
        self.bit_buffer = 0;
        self.bit_count = 0;
        if !self.block.is_empty() {
            let b = std::mem::take(&mut self.block);
            self.put(&[b.len() as u8]);
            self.put(&b);
        }
        self.put(&[0]);
    }
}

pub fn run_gif(job: &GifJob, cancel: &AtomicBool, progress: &mut dyn FnMut(Progress)) -> Result<GifOutcome, Error> {
    let part = PathBuf::from(format!("{}.fvgif.tmp", job.dst.display()));
    let r = make(job, &part, cancel, progress);
    if r.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    r.map_err(Error::from_text)
}

fn make(job: &GifJob, part: &PathBuf, cancel: &AtomicBool, progress: &mut dyn FnMut(Progress)) -> Result<GifOutcome, String> {
    let started = std::time::Instant::now();
    crate::mf::startup()?;
    let src = job.src.as_path();
    let movie = if crate::mp4::looks_like_mp4(src) { crate::mp4::open(src).ok().filter(|m| !m.fragmented) } else { None };
    let track = movie.as_ref().and_then(|m| m.video());
    let from = job.from.unwrap_or(0.0).max(0.0);
    let to = job.to.unwrap_or(f64::MAX / 4.0);
    let speed = if job.speed > 0.0 { job.speed } else { 1.0 };
    if job.to.is_some() && (to - from) / speed > 60.05 {
        return Err("A GIF can be a minute long at most (longer ones get huge): move the handles closer together".into());
    }
    // (nothing past the end of what the file shows: a clip trimmed without rewriting keeps pictures behind it)
    let to = track.map(|t| to.min(t.span() - 0.002)).unwrap_or(to);
    let fj = FrameJob { src, track, from, to, to_inclusive: true, turn: job.turn, as_stored: false, crop: job.crop, max_short: 0, max_long: job.long_side.max(16), pace: Pace { max_fps: if job.fps > 0.0 { job.fps } else { 15.0 }, speed }, expect: None, cancel };
    // twice through the part: first to pick the colours, then to write the pictures with them
    let mut colours = Colours::new();
    {
        let mut each = |px: &[u32], _w: u32, _h: u32, _t: f64| -> Result<(), String> {
            colours.add(px);
            Ok(())
        };
        let mut sink = PixelSink::new(&mut each);
        video::pump(&fj, &mut sink, &mut |p| progress(Progress { fraction: p * 0.3, step: "Making GIF".into() }))?;
    }
    colours.build();
    let file = std::fs::File::create(part).map_err(|e| crate::plain_io("The GIF can't be made", &e))?;
    let mut writer: Option<Writer<std::io::BufWriter<std::fs::File>>> = None;
    let mut file = Some(std::io::BufWriter::with_capacity(1 << 20, file));
    let (mut gw, mut gh, mut last) = (0u32, 0u32, 0.0f64);
    {
        let mut each = |px: &[u32], w: u32, h: u32, t: f64| -> Result<(), String> {
            if writer.is_none() {
                writer = Some(Writer::new(file.take().unwrap(), w, h, &colours));
                gw = w;
                gh = h;
            }
            writer.as_mut().unwrap().add(px, t, &colours);
            last = t;
            Ok(())
        };
        let mut sink = PixelSink::new(&mut each);
        video::pump(&fj, &mut sink, &mut |p| progress(Progress { fraction: 0.3 + p * 0.7, step: "Making GIF".into() }))?;
    }
    let w = writer.ok_or("No frames could be read from this part of the video")?;
    let frames = w.frames + 1;
    let delay = w.last_delay as f64 / 100.0;
    w.finish().map_err(|e| crate::plain_io("Writing the GIF failed", &e))?;
    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(crate::CANCELLED.into());
    }
    crate::put_in_place(&part, &job.dst, "The GIF can't be saved under that name")?;
    let bytes = std::fs::metadata(&job.dst).map(|m| m.len()).unwrap_or(0);
    crate::mf::dev().map(|d| d.flush());
    Ok(GifOutcome { path: job.dst.clone(), bytes, width: gw, height: gh, frames, seconds: last + delay, took: started.elapsed().as_secs_f64() })
}
