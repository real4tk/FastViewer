// Which subtitle line shows at a moment of the player's clock, and when that answer changes next.
//
// 1.x looked every 33 ms (a timer while playing) at the video's position, so a line came up 0-33 ms late and a
// line shorter than a tick could be missed. Here the player asks with its own clock (FastViewer 2.0: the HEARD
// sound's time, the same clock the pictures follow) whenever it draws a frame or jumps, and gets the line plus the
// clock time at which to ask again: the window can sleep until then (divide by the speed for wall time). Nothing
// polls, a line shows on the very frame its time comes, also after jumps, loops and speed changes.
//
// Overlapping lines (two speakers, a sign and a voice): 1.x showed only the line that started last and NOTHING once
// that one ended, even while an earlier, longer line was still on. `shown` gives every line that is on, oldest first;
// `line` the newest of them (1.x's choice while it lasts).
use crate::subs::Cue;

/// What to show at a moment.
#[derive(Clone, Debug, PartialEq)]
pub struct Shown {
    /// Indexes into the cues of every line that is on (oldest first); empty = nothing.
    pub lines: Vec<usize>,
    /// Clock time (seconds) at which `lines` may change next (f64::INFINITY: never again going forward).
    pub until: f64,
    /// Clock time at which the answer last changed (the start of what's shown, or the end of the line before).
    pub since: f64,
}

impl Shown {
    /// The newest line that is on.
    pub fn line(&self) -> Option<usize> {
        self.lines.last().copied()
    }
}

/// A video's subtitles ready for asking by time. `offset` moves them all (seconds; + = later).
#[derive(Clone, Debug, Default)]
pub struct CueTrack {
    cues: Vec<Cue>,
    /// For each i: the latest end among cues 0..=i (lets an overlap search stop early).
    reach: Vec<f64>,
    pub offset: f64,
}

impl CueTrack {
    pub fn new(mut cues: Vec<Cue>) -> CueTrack {
        cues.retain(|c| c.to > c.from && c.from.is_finite() && c.to.is_finite());
        cues.sort_by(|a, b| a.from.partial_cmp(&b.from).unwrap());
        let mut reach = Vec::with_capacity(cues.len());
        let mut r = f64::NEG_INFINITY;
        for c in &cues {
            r = r.max(c.to);
            reach.push(r);
        }
        CueTrack { cues, reach, offset: 0.0 }
    }

    pub fn cues(&self) -> &[Cue] {
        &self.cues
    }

    pub fn len(&self) -> usize {
        self.cues.len()
    }

    pub fn is_empty(&self) -> bool {
        self.cues.is_empty()
    }

    /// Lines change in place (the English arriving, the subtitle editor): same timing, so nothing else moves.
    pub fn cue_mut(&mut self, i: usize) -> Option<&mut Cue> {
        self.cues.get_mut(i)
    }

    /// Index of the last cue that starts at or before `t` (file time), or None.
    fn last_started(&self, t: f64) -> Option<usize> {
        let n = self.cues.partition_point(|c| c.from <= t);
        if n == 0 { None } else { Some(n - 1) }
    }

    /// What shows at clock time `t` (seconds on the player's clock: the heard sound while playing, the picture's
    /// place while paused or dragging the time bar).
    pub fn at(&self, t: f64) -> Shown {
        let t = t - self.offset;
        let mut lines = Vec::new();
        let mut until = f64::INFINITY;
        let mut since = f64::NEG_INFINITY;
        let last = self.last_started(t);
        if let Some(k) = last {
            // since = the latest start or end at or before t
            since = self.cues[k].from;
            let mut j = k as isize;
            while j >= 0 {
                let r = self.reach[j as usize];
                if r <= t {
                    since = since.max(r); // every cue up to j has ended by r
                    break;
                }
                let c = &self.cues[j as usize];
                if c.to > t {
                    lines.push(j as usize);
                    until = until.min(c.to);
                } else {
                    since = since.max(c.to);
                }
                j -= 1;
            }
            lines.reverse();
        }
        let next_start = match last {
            Some(k) => self.cues.get(k + 1).map(|c| c.from),
            None => self.cues.first().map(|c| c.from),
        };
        if let Some(s) = next_start {
            until = until.min(s);
        }
        if since == f64::NEG_INFINITY {
            since = 0.0;
        }
        Shown { lines, until: until + self.offset, since: since + self.offset }
    }

    /// 1.x's question: the newest line on at `t`, if any.
    pub fn line_at(&self, t: f64) -> Option<usize> {
        self.at(t).line()
    }

    /// The line to pick in a list when the video is at `t`: the one on, else the next one (1.x's subtitle editor and
    /// "translate from the line being watched").
    pub fn line_near(&self, t: f64) -> usize {
        let t = t - self.offset;
        self.cues.iter().position(|c| c.to > t).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cue(a: f64, b: f64) -> Cue {
        Cue { from: a, to: b, text: format!("{a}"), ..Default::default() }
    }

    #[test]
    fn simple() {
        let t = CueTrack::new(vec![cue(1.0, 2.0), cue(3.0, 4.0)]);
        assert_eq!(t.at(0.5), Shown { lines: vec![], until: 1.0, since: 0.0 });
        assert_eq!(t.at(1.0).lines, vec![0]);
        assert_eq!(t.at(1.5).until, 2.0);
        assert_eq!(t.at(2.0), Shown { lines: vec![], until: 3.0, since: 2.0 });
        assert_eq!(t.at(4.5).until, f64::INFINITY);
    }

    #[test]
    fn overlap() {
        let t = CueTrack::new(vec![cue(1.0, 10.0), cue(2.0, 3.0), cue(5.0, 6.0)]);
        assert_eq!(t.at(2.5).lines, vec![0, 1]);
        assert_eq!(t.at(2.5).until, 3.0);
        // 1.x showed nothing here: the newest line had ended, the long one was still on
        assert_eq!(t.at(4.0).lines, vec![0]);
        assert_eq!(t.at(4.0).until, 5.0);
        assert_eq!(t.at(10.5).lines, Vec::<usize>::new());
    }
}
