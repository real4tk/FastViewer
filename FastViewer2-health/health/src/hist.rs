// A small fixed histogram of times in ms: 64 buckets, four per doubling (each about 19 % wider than the one before),
// from 0.25 ms up to about 14 s. Adding a value is a log2 and an increment; "typical" and "90 % within" come out of it
// to within about 9 %, which is plenty for "1.1 ms" or "310 ms"; the exact slowest value is kept beside it.

pub const BUCKETS: usize = 64;
const BASE: f64 = 0.25;

#[derive(Clone, Debug, PartialEq)]
pub struct Hist(pub [u64; BUCKETS]);

impl Default for Hist {
    fn default() -> Self {
        Hist([0; BUCKETS])
    }
}

/// Which bucket a time falls in: 0 = up to 0.25 ms, b = (0.25 x 2^((b-1)/4), 0.25 x 2^(b/4)].
#[inline]
pub fn bucket(ms: f64) -> usize {
    if !(ms > BASE) {
        return 0;
    }
    let b = ((ms / BASE).log2() * 4.0).ceil() as i64;
    b.clamp(1, BUCKETS as i64 - 1) as usize
}

/// The value a bucket stands for (the middle of its range, on the log scale).
pub fn value(b: usize) -> f64 {
    if b == 0 { BASE * 0.6 } else { BASE * 2f64.powf((b as f64 - 0.5) / 4.0) }
}

/// The top of a bucket's range.
pub fn upper(b: usize) -> f64 {
    BASE * 2f64.powf(b as f64 / 4.0)
}

impl Hist {
    #[inline]
    pub fn add(&mut self, ms: f64) {
        let b = &mut self.0[bucket(ms)];
        *b = b.saturating_add(1);
    }
    pub fn n(&self) -> u64 {
        self.0.iter().fold(0u64, |a, &b| a.saturating_add(b))
    }
    pub fn merge(&mut self, o: &Hist) {
        for i in 0..BUCKETS {
            self.0[i] = self.0[i].saturating_add(o.0[i]);
        }
    }
    /// The value below which `p` (0..1) of the times fall.
    pub fn percentile(&self, p: f64) -> f64 {
        let n = self.n();
        if n == 0 {
            return 0.0;
        }
        let want = ((p * n as f64).ceil() as u64).clamp(1, n);
        let mut seen = 0;
        for (b, &c) in self.0.iter().enumerate() {
            seen += c;
            if seen >= want {
                return value(b);
            }
        }
        value(BUCKETS - 1)
    }
    /// How many are in buckets that lie wholly above `ms`.
    pub fn over(&self, ms: f64) -> u64 {
        (0..BUCKETS).filter(|&b| b > 0 && upper(b - 1) >= ms).map(|b| self.0[b]).sum()
    }
    /// "5:12,9:300" (bucket:count, only the used ones).
    pub fn to_text(&self) -> String {
        let v: Vec<String> = (0..BUCKETS).filter(|&b| self.0[b] > 0).map(|b| format!("{b}:{}", self.0[b])).collect();
        v.join(",")
    }
    pub fn from_text(s: &str) -> Hist {
        let mut h = Hist::default();
        for p in s.split(',') {
            if let Some((b, c)) = p.split_once(':') {
                if let (Ok(b), Ok(c)) = (b.parse::<usize>(), c.parse::<u64>()) {
                    if b < BUCKETS {
                        h.0[b] = h.0[b].saturating_add(c);
                    }
                }
            }
        }
        h
    }
}
