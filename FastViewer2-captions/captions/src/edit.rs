// The subtitle editor's changes (1.x's SubEditor.cs, its "edits" part), without any UI: phase 4c's pane calls these
// and redraws. Every change keeps the lines in order of starting time and returns the line to select; Undo takes
// back whole snapshots (200 at most). Like 1.x, a text edit takes ONE snapshot when its box gets focus
// (`snapshot()`), not one per key.
use crate::subs::{Cue, reading_time};

pub struct Editor {
    pub cues: Vec<Cue>,
    undo: Vec<Vec<Cue>>,
    /// The total of "Shift all" (shown in the pane).
    pub shift_total: f64,
    /// Anything changed since opening (the pane says "changed").
    pub changed: bool,
}

const MAX_UNDO: usize = 200;

impl Editor {
    pub fn new(cues: Vec<Cue>) -> Editor {
        Editor { cues, undo: Vec::new(), shift_total: 0.0, changed: false }
    }

    pub fn snapshot(&mut self) {
        self.undo.push(self.cues.clone());
        if self.undo.len() > MAX_UNDO {
            self.undo.remove(0);
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo.is_empty()
    }

    /// Back one step; returns the line to select (as close to `sel` as there is).
    pub fn undo(&mut self, sel: usize) -> Option<usize> {
        let back = self.undo.pop()?;
        self.cues = back;
        self.changed = true;
        if self.cues.is_empty() { None } else { Some(sel.min(self.cues.len() - 1)) }
    }

    /// The text of line `i` as typed (CRLF -> LF, no empty lines at the ends). Take a snapshot first (on focus).
    pub fn set_text(&mut self, i: usize, text: &str) {
        if let Some(c) = self.cues.get_mut(i) {
            let new = text.replace("\r\n", "\n").trim_matches('\n').to_string();
            // (20 Dec 2026: every style of an edited line was thrown away; they follow the text now)
            c.styles = crate::subs::remap_styles(&c.text, &new, &c.styles);
            c.text = new;
            self.changed = true;
        }
    }

    pub fn set_english(&mut self, i: usize, text: &str) {
        if let Some(c) = self.cues.get_mut(i) {
            let t = text.replace("\r\n", "\n").trim_matches('\n').to_string();
            c.en = if t.is_empty() { None } else { Some(t) };
            self.changed = true;
        }
    }

    fn resort(&mut self, i: usize) -> usize {
        let key = (self.cues[i].from, self.cues[i].to, self.cues[i].text.clone());
        self.cues.sort_by(|a, b| a.from.partial_cmp(&b.from).unwrap_or(std::cmp::Ordering::Equal));
        self.changed = true;
        self.cues.iter().position(|c| (c.from, c.to, c.text.clone()) == key).unwrap_or(0)
    }

    /// The -/+ buttons: start or end by `by` seconds (a line stays at least 0.2 s, never before 0).
    pub fn nudge(&mut self, i: usize, start: bool, by: f64) -> usize {
        if i >= self.cues.len() {
            return i;
        }
        self.snapshot();
        let c = &mut self.cues[i];
        if start {
            c.from = (c.from + by).min(c.to - 0.2).max(0.0);
        } else {
            c.to = (c.to + by).max(c.from + 0.2);
        }
        self.resort(i)
    }

    /// "Now": start or end at the video's moment `now` (a start past the end moves the end to its reading time).
    pub fn set_now(&mut self, i: usize, start: bool, now: f64) -> usize {
        if i >= self.cues.len() {
            return i;
        }
        self.snapshot();
        let c = &mut self.cues[i];
        if start {
            c.from = now;
            if c.to < c.from + 0.2 {
                c.to = c.from + 0.2f64.max(reading_time(&c.text));
            }
        } else {
            c.to = (c.from + 0.2).max(now);
        }
        self.resort(i)
    }

    /// Shift all: every line by `by` seconds (nothing before the start of the video).
    pub fn shift_all(&mut self, by: f64) {
        if self.cues.is_empty() {
            return;
        }
        let first = self.cues.iter().map(|c| c.from).fold(f64::MAX, f64::min);
        // (never later when "earlier" was asked: a first line that starts before 0 jumped 1 s ahead: second code review, D5)
        let by = if by < 0.0 { by.max((-first).min(0.0)) } else { by };
        // (2.0.0 final check: nothing moves, the first line is at 0 already: no undo step, not "changed")
        if by == 0.0 {
            return;
        }
        self.snapshot();
        for c in self.cues.iter_mut() {
            c.from += by;
            c.to += by;
        }
        self.shift_total += by;
        self.changed = true;
    }

    /// Delete line `i`; returns the line to select.
    pub fn delete(&mut self, i: usize) -> Option<usize> {
        if i >= self.cues.len() {
            return None;
        }
        self.snapshot();
        self.cues.remove(i);
        self.changed = true;
        if self.cues.is_empty() { None } else { Some(i.min(self.cues.len() - 1)) }
    }

    /// Merge with next: joined text (two lines when over 42 characters and neither has two), the English joined,
    /// the later end.
    pub fn merge(&mut self, i: usize) -> usize {
        if i + 1 >= self.cues.len() {
            return i;
        }
        self.snapshot();
        let b = self.cues.remove(i + 1);
        let a = &mut self.cues[i];
        let joined = format!("{} {}", a.text, b.text).trim().to_string();
        let new = if joined.chars().count() > 42 && !a.text.contains('\n') && !b.text.contains('\n') { format!("{}\n{}", a.text.trim(), b.text.trim()) } else { joined };
        // (both lines' styles stay: the second line's move behind the first's text)
        let lead_a = a.text.chars().take_while(|c| c.is_whitespace()).map(|c| c.len_utf16() as u32).sum::<u32>();
        let len_a = a.text.trim().encode_utf16().count() as u32;
        let lead_b = b.text.chars().take_while(|c| c.is_whitespace()).map(|c| c.len_utf16() as u32).sum::<u32>();
        let total = new.encode_utf16().count() as u32;
        let mut st: Vec<crate::subs::Style> = Vec::new();
        for (list, lead, base) in [(&a.styles, lead_a, 0u32), (&b.styles, lead_b, if len_a == 0 { 0 } else { len_a + 1 })] {
            for s in list.iter() {
                let x = (s.start.saturating_sub(lead) + base).min(total);
                let y = ((s.start + s.len).saturating_sub(lead) + base).min(total);
                if y > x {
                    st.push(crate::subs::Style { start: x, len: y - x, ..*s });
                }
            }
        }
        a.text = new;
        a.styles = st;
        if a.en.as_ref().is_some_and(|e| !e.is_empty()) || b.en.as_ref().is_some_and(|e| !e.is_empty()) {
            a.en = Some(format!("{} {}", a.en.clone().unwrap_or_default(), b.en.unwrap_or_default()).trim().to_string());
        }
        a.to = a.to.max(b.to);
        self.changed = true;
        i
    }

    /// "Add line here" at the video's moment `now`: the line on screen ends there, the new one lasts up to 2 s
    /// (at least 0.5 s, up to the next line). Returns its index (type its text next).
    pub fn add(&mut self, now: f64) -> usize {
        self.snapshot();
        let after = self.cues.iter().rposition(|c| c.from <= now);
        let next = after.map(|a| a + 1).unwrap_or(0);
        let next_start = self.cues.get(next).map(|c| c.from).unwrap_or(f64::MAX);
        if let Some(a) = after {
            if self.cues[a].to > now {
                self.cues[a].to = (self.cues[a].from + 0.2).max(now);
            }
        }
        let c = Cue { from: now, to: (now + 2.0).min((now + 0.5).max(next_start)), ..Default::default() };
        self.cues.insert(next, c);
        self.changed = true;
        next
    }

    /// The lines as they will be saved (empty lines left out, 1.x's Save; one moved wholly before the start too: it came
    /// back at 0).
    pub fn to_save(&self) -> Vec<Cue> {
        self.cues.iter().filter(|c| !c.text.trim().is_empty() && c.to > 0.0).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn cue(a: f64, b: f64, t: &str) -> Cue {
        Cue { from: a, to: b, text: t.into(), ..Default::default() }
    }

    /// 2.0.0 final check: Shift all back with the first line at 0 already changes nothing and adds no undo step.
    #[test]
    fn shift_at_zero_is_no_step() {
        let mut e = Editor::new(vec![cue(0.0, 1.0, "one"), cue(2.0, 3.0, "two")]);
        e.shift_all(-0.5);
        assert!(!e.can_undo());
        assert!(!e.changed);
        e.shift_all(0.5);
        assert!(e.can_undo());
        assert_eq!(e.cues[0].from, 0.5);
    }

    #[test]
    fn edits() {
        let mut e = Editor::new(vec![cue(1.0, 3.0, "one"), cue(4.0, 5.0, "two"), cue(6.0, 7.0, "three")]);
        assert_eq!(e.add(2.0), 1);
        assert_eq!(e.cues[0].to, 2.0);
        assert_eq!(e.cues[1].to, 4.0);
        e.set_text(1, "new\r\n");
        assert_eq!(e.cues[1].text, "new");
        assert_eq!(e.merge(1), 1);
        assert_eq!(e.cues[1].text, "new two");
        assert_eq!(e.cues[1].to, 5.0);
        assert_eq!(e.nudge(2, true, -10.0), 0); // start moved before everything: sorted to the top
        e.shift_all(-100.0);
        assert_eq!(e.cues[0].from, 0.0);
        let n = e.cues.len();
        e.delete(0);
        assert_eq!(e.cues.len(), n - 1);
        e.undo(0);
        assert_eq!(e.cues.len(), n);
        assert!(e.can_undo());
    }
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
#[cfg(test)]
mod proof_s4 {
    use super::*;
    fn cue(a: f64, b: f64, t: &str) -> Cue {
        Cue { from: a, to: b, text: t.into(), ..Default::default() }
    }

    /// The lines as subs_move (viewer_subplay.rs:40) hands them over after Z x 10 with a first line at 0:00.
    #[test]
    fn d5_earlier_is_never_later() {
        let mut e = Editor::new(vec![cue(-1.0, 1.0, "a"), cue(2.0, 3.0, "b")]);
        e.shift_all(-0.1);
        assert!(e.cues[1].from <= 2.0, "0.1 s earlier put the line at {} (was 2.0)", e.cues[1].from);
    }
    #[test]
    fn d5_a_tenth_later_is_a_tenth() {
        let mut e = Editor::new(vec![cue(-1.0, 1.0, "a"), cue(2.0, 3.0, "b")]);
        e.shift_all(0.1);
        assert!((e.cues[1].from - 2.1).abs() < 1e-6, "0.1 s later put the line at {} (was 2.0)", e.cues[1].from);
    }
    /// A line wholly before the start of the video is written as 0 --> 0 and read back as a line at 0:00.
    #[test]
    fn d5_a_line_before_the_start_does_not_come_back() {
        let e = Editor::new(vec![cue(-1.5, -0.5, "gone"), cue(5.0, 6.0, "b")]);
        let back = crate::subs::parse(&crate::subs::to_srt(&e.to_save()));
        assert_eq!(back.len(), 1, "{back:?}");
    }
}

