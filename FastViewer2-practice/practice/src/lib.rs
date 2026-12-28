//! FastViewer 2.0's word practice, without any UI: cards made from the words saved in FastViewer (words.jsonl, read
//! only), when each word comes back (FSRS-6), a short session, and the progress file.
//!
//! The app (viewer_practice.rs) shows it: `words::read` + `Progress::open` -> `Session::plan` -> `Session::card` ->
//! `Session::answer`, until `card` is None -> `Session::summary`. Times are passed in (`Clock`), so everything here can
//! be tested for any day. No dependencies, no Windows calls, no network.
pub mod card;
pub mod common;
pub mod fsrs;
pub mod json;
pub mod meanings;
pub mod moved;
pub mod progress;
pub mod session;
pub mod words;

pub use card::{Card, Prompt};
pub use progress::{Ask, Grade, How, Progress, State};
pub use session::{Pick, Session};
pub use words::SavedWord;

/// Now, and the PC's distance from UTC, in seconds. A practice day starts at 4 in the morning (a session just after
/// midnight still belongs to the evening), so "tomorrow" is the next day, not 24 hours later.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clock {
    pub now: i64,
    pub utc_offset: i64,
}

pub const DAY: i64 = 86_400;

impl Clock {
    /// From the local date and time (what the app gets from Windows): the time zone is the difference, in quarters.
    pub fn local(now: i64, y: i64, m: i64, d: i64, h: i64, min: i64) -> Clock {
        // days since 1970-01-01 (Howard Hinnant's days_from_civil)
        let y = if m <= 2 { y - 1 } else { y };
        let era = y.div_euclid(400);
        let yoe = y - era * 400;
        let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
        let days = era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468;
        let off = days * DAY + h * 3600 + min * 60 - now;
        Clock { now, utc_offset: (off as f64 / 900.0).round() as i64 * 900 }
    }

    pub fn day(&self) -> i64 {
        (self.now + self.utc_offset - 4 * 3600).div_euclid(DAY)
    }
}

/// Small repeatable random numbers (order of a session, the four choices, spreading of due days).
pub(crate) struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Rng {
        Rng(seed ^ 0x9E37_79B9_7F4A_7C15 | 1)
    }
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// 0.0 .. 1.0
    pub fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.unit() * n as f64) as usize
    }
    pub fn shuffle<T>(&mut self, v: &mut [T]) {
        for i in (1..v.len()).rev() {
            v.swap(i, self.below(i + 1));
        }
    }
}

pub(crate) fn hash(s: &str) -> u64 {
    s.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3))
}

#[cfg(test)]
mod tests;
