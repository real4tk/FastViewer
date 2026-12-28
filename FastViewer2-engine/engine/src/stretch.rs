// Faster or slower sound at the same pitch (WSOLA, port of 1.29's Stretch.cs): the sound is cut into 20 ms windows
// that overlap by half; for every 10 ms out, the window is taken from about speed x 10 ms further on in the input, at
// the place within 15 ms of that where it lines up best with what was just played (no phase jumps, no warble). At
// exactly 1x the sound passes through untouched. Stereo f32 at 48 kHz.
//
// "Change pitch with speed" uses `Resample` instead (plain reading at a pace, like a tape).

const N: usize = 960; // window 20 ms
const H: usize = 480; // step 10 ms
const S: i64 = 720; // search 15 ms either way

pub struct Stretch {
    pub speed: f64,
    win: Vec<f32>,
    /// Input (stereo), from input frame `start` on; `mono` = l + r for the search.
    buf: Vec<f32>,
    mono: Vec<f32>,
    start: i64,
    /// The second half of the last window, still to be added to the next.
    tail: Vec<f32>,
    prev: i64,
    /// Where the next window would begin without searching (input frames, even pace).
    pub ana: f64,
    any: bool,
}

impl Stretch {
    pub fn new() -> Stretch {
        let win = (0..N).map(|i| (0.5 - 0.5 * (2.0 * std::f64::consts::PI * i as f64 / N as f64).cos()) as f32).collect();
        Stretch { speed: 1.0, win, buf: Vec::new(), mono: Vec::new(), start: 0, tail: vec![0.0; H * 2], prev: -1, ana: 0.0, any: false }
    }

    pub fn reset(&mut self) {
        self.buf.clear();
        self.mono.clear();
        self.start = 0;
        self.prev = -1;
        self.ana = 0.0;
        self.any = false;
        self.tail.iter_mut().for_each(|x| *x = 0.0);
    }

    fn in_end(&self) -> i64 {
        self.start + (self.mono.len() as i64)
    }

    /// Input frames held (pushed but not yet consumed at the even pace).
    pub fn pending_frames(&self) -> f64 {
        (self.in_end() as f64 - self.ana).max(0.0)
    }

    pub fn push(&mut self, frames: &[f32]) {
        self.trim();
        if !self.any {
            self.any = true;
            self.ana = self.in_end() as f64;
        }
        for f in frames.chunks_exact(2) {
            self.buf.push(f[0]);
            self.buf.push(f[1]);
            self.mono.push(f[0] + f[1]);
        }
    }

    /// Drops what no window can reach any more.
    fn trim(&mut self) {
        let keep = (if self.prev < 0 { self.ana as i64 } else { self.prev }).min(self.ana as i64 - S) - 8;
        let drop = (keep - self.start).clamp(0, self.mono.len() as i64) as usize;
        if drop < 48000 {
            return;
        }
        self.buf.drain(..drop * 2);
        self.mono.drain(..drop);
        self.start += drop as i64;
    }

    /// As much sound out as the input allows (10 ms at a time), appended to `out` (stereo). Returns frames made.
    pub fn pull(&mut self, out: &mut Vec<f32>, max_frames: usize) -> usize {
        let mut made = 0;
        while made + H <= max_frames {
            let exact = (self.speed - 1.0).abs() < 1e-6;
            let t = if self.prev < 0 { self.ana.round() as i64 } else { self.prev + H as i64 };
            let nominal = if exact { t } else { self.ana.round() as i64 };
            let b;
            if self.prev < 0 || exact {
                b = if self.prev < 0 { nominal } else { t };
                if b + N as i64 > self.in_end() || b < self.start {
                    break;
                }
            } else {
                if (nominal + S).max(t) + N as i64 > self.in_end() {
                    break;
                }
                b = self.best(t, nominal);
            }
            let at = (b - self.start) as usize;
            for i in 0..H {
                let w = self.win[i];
                out.push(self.tail[i * 2] + w * self.buf[(at + i) * 2]);
                out.push(self.tail[i * 2 + 1] + w * self.buf[(at + i) * 2 + 1]);
                self.tail[i * 2] = self.win[H + i] * self.buf[(at + H + i) * 2];
                self.tail[i * 2 + 1] = self.win[H + i] * self.buf[(at + H + i) * 2 + 1];
            }
            made += H;
            // counted at the even pace (the clock never wobbles by the 15 ms searched)
            let next = if self.prev < 0 { b as f64 + H as f64 * if exact { 1.0 } else { self.speed } } else if exact { (b + H as i64) as f64 } else { self.ana + H as f64 * self.speed };
            self.ana = next;
            self.prev = b;
        }
        made
    }

    fn best(&self, t: i64, nominal: i64) -> i64 {
        let tt = (t - self.start) as usize;
        let mut te = 0.0f64;
        let mut j = 0;
        while j < N {
            let v = self.mono[tt + j] as f64;
            te += v * v;
            j += 4;
        }
        if te < 1e-7 * N as f64 {
            return nominal; // silence: anywhere is fine
        }
        let lo = self.start.max(nominal - S);
        let hi = nominal + S;
        let mut best = nominal;
        let mut bs = f64::MIN;
        let mut c = lo;
        while c <= hi {
            let s = self.score(tt, (c - self.start) as usize, 4);
            if s > bs {
                bs = s;
                best = c;
            }
            c += 6;
        }
        let center = best;
        bs = f64::MIN;
        for c in lo.max(center - 6)..=hi.min(center + 6) {
            let s = self.score(tt, (c - self.start) as usize, 2);
            if s > bs {
                bs = s;
                best = c;
            }
        }
        best
    }

    fn score(&self, tt: usize, cc: usize, every: usize) -> f64 {
        let (mut xy, mut yy) = (0.0f64, 1e-9f64);
        let mut j = 0;
        while j < N {
            let y = self.mono[cc + j] as f64;
            xy += self.mono[tt + j] as f64 * y;
            yy += y * y;
            j += every;
        }
        xy / yy.sqrt()
    }
}

/// Plain reading at a pace (the pitch moves with the speed), straight lines between samples, the reading place
/// carried from piece to piece (no step at piece joints: 1.30's crackling).
pub struct Resample {
    pub speed: f64,
    buf: Vec<f32>,
    /// Reading place inside `buf` (frames).
    pos: f64,
    /// Input frames consumed so far (even pace, for the clock).
    pub ana: f64,
}

impl Resample {
    pub fn new() -> Resample {
        Resample { speed: 1.0, buf: Vec::new(), pos: 0.0, ana: 0.0 }
    }
    pub fn reset(&mut self) {
        self.buf.clear();
        self.pos = 0.0;
        self.ana = 0.0;
    }
    pub fn push(&mut self, frames: &[f32]) {
        let drop = (self.pos.floor() as usize).saturating_sub(2).min(self.buf.len() / 2);
        if drop > 4096 {
            self.buf.drain(..drop * 2);
            self.pos -= drop as f64;
        }
        self.buf.extend_from_slice(frames);
    }
    pub fn pending_frames(&self) -> f64 {
        (self.buf.len() as f64 / 2.0 - self.pos).max(0.0)
    }
    pub fn pull(&mut self, out: &mut Vec<f32>, max_frames: usize) -> usize {
        let n = self.buf.len() / 2;
        let mut made = 0;
        while made < max_frames {
            let i = self.pos.floor() as usize;
            if i + 1 >= n {
                break;
            }
            let f = (self.pos - i as f64) as f32;
            out.push(self.buf[i * 2] + (self.buf[i * 2 + 2] - self.buf[i * 2]) * f);
            out.push(self.buf[i * 2 + 1] + (self.buf[i * 2 + 3] - self.buf[i * 2 + 1]) * f);
            self.pos += self.speed;
            self.ana += self.speed;
            made += 1;
        }
        made
    }
}

/// Peak limiter (1.30's PeakLimiter in floats): 2 ms look-ahead, the lowest gain any sample in the next 2 ms needs,
/// averaged over the same 2 ms (no step in the gain), release ~80 ms. Ceiling -0.2 dBFS. Output is `DELAY` frames late.
pub struct Limiter {
    need: [f32; D],
    mins: [f32; D],
    dl: [f32; D],
    dr: [f32; D],
    at: usize,
    sum: f32,
    env: f32,
    release: f32,
    pub reductions: u64,
}
const D: usize = 96;
pub const DELAY: usize = D - 1;
const CEIL: f32 = 0.977;

impl Limiter {
    pub fn new() -> Limiter {
        Limiter { need: [1.0; D], mins: [1.0; D], dl: [0.0; D], dr: [0.0; D], at: 0, sum: D as f32, env: 1.0, release: (1.0 - (-1.0f64 / (0.08 * 48000.0)).exp()) as f32, reductions: 0 }
    }
    pub fn process(&mut self, frames: &mut [f32]) {
        for f in frames.chunks_exact_mut(2) {
            let (l, r) = (f[0], f[1]);
            let peak = l.abs().max(r.abs());
            self.need[self.at] = if peak > CEIL { CEIL / peak } else { 1.0 };
            let mut m = 1.0f32;
            for &k in self.need.iter() {
                if k < m {
                    m = k;
                }
            }
            self.sum += m - self.mins[self.at];
            self.mins[self.at] = m;
            let a = self.sum / D as f32;
            self.env = if a < self.env { a } else { self.env + (a - self.env) * self.release };
            if self.env < 0.9999 {
                self.reductions += 1;
            }
            let back = (self.at + 1) % D;
            let (ol, or) = (self.dl[back] * self.env, self.dr[back] * self.env);
            self.dl[self.at] = l;
            self.dr[self.at] = r;
            self.at = (self.at + 1) % D;
            f[0] = ol.clamp(-1.0, 1.0);
            f[1] = or.clamp(-1.0, 1.0);
        }
    }
}
