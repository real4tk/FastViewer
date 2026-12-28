//! FSRS-6 (Free Spaced Repetition Scheduler, open-spaced-repetition; formulas and default numbers as in py-fsrs, MIT,
//! Copyright (c) 2022 Open Spaced Repetition), written for this lib and checked against py-fsrs's own test numbers.
//!
//! Each word has a stability (days until the chance of remembering it falls to 90%) and a difficulty (1..10). Knowing
//! a word makes it more stable (more so when it was nearly forgotten), missing it makes it much less.
use crate::progress::Grade;

pub const W: [f64; 21] = [
    0.212, 1.2931, 2.3065, 8.2956, 6.4133, 0.8334, 3.0194, 0.001, 1.8722, 0.1666, 0.796, 1.4835, 0.0614, 0.2629, 1.6483, 0.6014, 1.8729, 0.5425, 0.0912, 0.0658, 0.1542,
];
/// A word comes back when the chance of still knowing it has dropped to this.
pub const RETENTION: f64 = 0.9;
/// Nothing is put away for longer than this (days): a year, not FSRS's 100 (words from a series someone is watching).
pub const LONGEST: i64 = 365;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Memory {
    pub stability: f64,
    pub difficulty: f64,
}

fn factor() -> f64 {
    0.9f64.powf(-1.0 / W[20]) - 1.0
}

/// The chance (0..1) of still knowing it `days` after the last time.
pub fn recall(m: Memory, days: i64) -> f64 {
    (1.0 + factor() * days.max(0) as f64 / m.stability).powf(-W[20])
}

fn first_difficulty(g: f64) -> f64 {
    W[4] - (W[5] * (g - 1.0)).exp() + 1.0
}

/// The memory after an answer; `before` = None for a word never asked, `days` = whole days since the last answer.
pub fn step(before: Option<Memory>, days: i64, grade: Grade) -> Memory {
    let g = grade.number() as f64;
    let good = g >= 2.0;
    let Some(Memory { stability: s, difficulty: d }) = before else {
        return Memory { stability: W[grade.number() as usize - 1].max(0.001), difficulty: first_difficulty(g).clamp(1.0, 10.0) };
    };
    let s2 = if days < 1 {
        // again on the same day
        let inc = (W[17] * (g - 3.0 + W[18])).exp() * s.powf(-W[19]);
        s * if good { inc.max(1.0) } else { inc }
    } else {
        let r = recall(before.unwrap(), days);
        if good {
            s * (1.0 + W[8].exp() * (11.0 - d) * s.powf(-W[9]) * (((1.0 - r) * W[10]).exp() - 1.0))
        } else {
            let long = W[11] * d.powf(-W[12]) * ((s + 1.0).powf(W[13]) - 1.0) * ((1.0 - r) * W[14]).exp();
            long.min(s / (W[17] * W[18]).exp())
        }
    };
    let moved = d + (10.0 - d) * -(W[6] * (g - 3.0)) / 9.0;
    let d2 = W[7] * first_difficulty(4.0) + (1.0 - W[7]) * moved;
    Memory { stability: s2.max(0.001), difficulty: d2.clamp(1.0, 10.0) }
}

/// Days until it is asked again: at least 1.
pub fn interval(m: Memory, longest: i64) -> i64 {
    let i = m.stability / factor() * (RETENTION.powf(-1.0 / W[20]) - 1.0);
    // (Python's round, which the test numbers come from, takes a half to the even number)
    (i.round_ties_even() as i64).clamp(1, longest)
}

/// `days` moved a little (`unit` = 0..1), so words saved together don't all come back on one day. py-fsrs's ranges;
/// under 2.5 days nothing moves.
pub fn spread(days: i64, unit: f64, longest: i64) -> i64 {
    let i = days as f64;
    if i < 2.5 {
        return days;
    }
    let part = |from: f64, to: f64, f: f64| f * (i.min(to) - from).max(0.0);
    let delta = 1.0 + part(2.5, 7.0, 0.15) + part(7.0, 20.0, 0.1) + part(20.0, f64::MAX, 0.05);
    let lo = ((i - delta).round_ties_even() as i64).max(2);
    let hi = ((i + delta).round_ties_even() as i64).min(longest).max(lo);
    (lo + (unit * (hi - lo + 1) as f64) as i64).min(hi)
}
