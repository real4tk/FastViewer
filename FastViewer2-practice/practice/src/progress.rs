//! The progress file (practice.jsonl): one line for every answer, only ever added to. A word's state is its newest
//! line. So an answer is safe the moment it is given, two windows can practise at once, and a line cut off by a power
//! cut costs one answer. The word list is another file and is never opened for writing.
//!
//! A word is first asked for its meaning, and for itself (the gap card) only after its meaning was known on
//! `KNOWN_DAYS` days since it was last missed. Lines without "ask" are from the first cards (21 and 22 Dec 2026), which
//! showed the English line while the word could be heard: they say nothing about knowing a word and are passed over.
//! The first time such a file is opened it is copied beside itself ("practice-old.jsonl").
use crate::fsrs::{self, Memory};
use crate::{Clock, Rng, hash, json};
use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

/// Two answers: known, or not. (FSRS's 1 "Again" and 3 "Good"; its Hard and Easy are not offered.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grade {
    Missed,
    Knew,
}
impl Grade {
    pub fn number(self) -> u8 {
        if self == Grade::Missed { 1 } else { 3 }
    }
}

/// How the word was answered (kept for later; both count the same).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    Thought,
    Picked,
}

/// What a card asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ask {
    /// The word stands in its line: what does it mean?
    Meaning,
    /// The English is there and the word is not: which word is it?
    Gap,
}

/// The gap card comes once the meaning was known on this many different days, none missed in between.
pub const KNOWN_DAYS: u32 = 3;
/// Until then a word is never put away for longer than this (days), so that takes about a week and not two months.
pub const MEANING_LONGEST: i64 = 4;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct State {
    /// What was asked last, and on how many days the meaning was known since it was last missed.
    pub ask: Ask,
    pub known: u32,
    /// (of what was asked last: thinking of a word starts anew, however well its meaning is known)
    pub memory: Memory,
    /// The practice day of the last answer and the day it is due again (`Clock::day`).
    pub last: i64,
    pub due: i64,
    pub answers: u32,
    pub missed: u32,
}

impl State {
    /// What to ask next.
    pub fn next(&self) -> Ask {
        if self.known >= KNOWN_DAYS { Ask::Gap } else { Ask::Meaning }
    }
}

pub struct Progress {
    path: PathBuf,
    /// How far the file was read.
    read: u64,
    states: HashMap<String, State>,
    /// Picking from four was on last time.
    pick: bool,
    /// The scenes play slower until that is turned off.
    slower: bool,
    /// The file has answers to the first cards.
    old: bool,
    /// Answers that couldn't be written (the file was held by another program): they go in before the next one.
    owed: HashMap<String, State>,
}

impl Progress {
    /// Reads the file (a missing one = nothing practised yet; it is made with the first answer).
    pub fn open(path: &Path) -> std::io::Result<Progress> {
        let mut p = Progress { path: path.to_path_buf(), read: 0, states: HashMap::new(), pick: false, slower: false, old: false, owed: HashMap::new() };
        p.refresh()?;
        if p.old {
            // (nothing in the file itself is taken out: without a copy, too, every line stays)
            let to = p.old_copy();
            if !to.exists() {
                let _ = std::fs::copy(path, &to);
            }
        }
        Ok(p)
    }

    /// Where the copy of a file with answers to the first cards is.
    pub fn old_copy(&self) -> PathBuf {
        let name = self.path.file_stem().unwrap_or_default().to_string_lossy();
        self.path.with_file_name(format!("{name}-old.jsonl"))
    }

    pub fn state(&self, id: &str) -> Option<&State> {
        self.states.get(id)
    }

    /// Thinking of the word or picking it from four: how it was last, kept as a line of its own.
    pub fn pick(&self) -> bool {
        self.pick
    }
    pub fn set_pick(&mut self, on: bool) -> std::io::Result<()> {
        self.pick = on;
        self.add(if on { "{\"mode\":\"pick\"}\n" } else { "{\"mode\":\"think\"}\n" })
    }

    /// Scenes at 0.75x: how it was last, kept the same way.
    pub fn slower(&self) -> bool {
        self.slower
    }
    pub fn set_slower(&mut self, on: bool) -> std::io::Result<()> {
        self.slower = on;
        self.add(if on { "{\"speed\":\"slower\"}\n" } else { "{\"speed\":\"normal\"}\n" })
    }

    /// Takes in what another window added since.
    pub fn refresh(&mut self) -> std::io::Result<()> {
        let mut f = match std::fs::File::open(&self.path) {
            Ok(f) => f,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                // (gone, not just never made: answers that couldn't be saved still count in this session)
                if self.read > 0 {
                    self.read = 0;
                    self.states.clear();
                }
                return Ok(());
            }
            Err(e) => return Err(e),
        };
        let len = f.metadata()?.len();
        if len < self.read {
            self.read = 0; // (another file was put in its place)
            self.states.clear();
        }
        f.seek(SeekFrom::Start(self.read))?;
        let mut b = Vec::new();
        f.read_to_end(&mut b)?;
        // only whole lines; the rest is read again next time
        let whole = b.iter().rposition(|c| *c == b'\n').map(|i| i + 1).unwrap_or(0);
        for l in String::from_utf8_lossy(&b[..whole]).lines() {
            if let Some((id, s)) = line_state(l) {
                self.states.insert(id, s);
            } else if let Some(j) = json::parse(l) {
                if let Some(m) = j.text("mode") {
                    self.pick = m == "pick";
                } else if let Some(s) = j.text("speed") {
                    self.slower = s == "slower";
                } else if let Some(id) = j.text("new") {
                    self.states.remove(&id); // (its first answer was taken back)
                } else if j.text("word").is_some() && j.text("ask").is_none() {
                    self.old = true;
                }
            }
        }
        self.read += whole as u64;
        Ok(())
    }

    /// What an answer would lead to (nothing is written).
    pub fn after(&self, id: &str, ask: Ask, grade: Grade, clock: Clock) -> State {
        let old = self.states.get(id).copied();
        let today = clock.day();
        // the first gap card of a word: nothing is known yet about thinking of it
        let base = old.filter(|o| ask == Ask::Meaning || o.ask == Ask::Gap);
        let days = base.map(|o| (today - o.last).max(0)).unwrap_or(0);
        let memory = fsrs::step(base.map(|o| o.memory), days, grade);
        let known = match (ask, grade, old) {
            (_, Grade::Missed, _) => 0,
            (Ask::Meaning, _, None) => 1,
            // (a day counts once, and not when it began with not knowing)
            (Ask::Meaning, _, Some(o)) => (o.known + (o.last != today) as u32).min(KNOWN_DAYS),
            (Ask::Gap, _, o) => o.map(|o| o.known).unwrap_or(0).max(KNOWN_DAYS),
        };
        let longest = if ask == Ask::Meaning { MEANING_LONGEST } else { fsrs::LONGEST };
        let answers = old.map(|o| o.answers).unwrap_or(0) + 1;
        let due = match grade {
            // missed: due at once, also when the session is stopped before it came back
            Grade::Missed => today,
            Grade::Knew => {
                let i = fsrs::interval(memory, longest);
                today + fsrs::spread(i, Rng::new(hash(id) ^ answers as u64).unit(), longest)
            }
        };
        State { ask, known, memory, last: today, due, answers, missed: old.map(|o| o.missed).unwrap_or(0) + (grade == Grade::Missed) as u32 }
    }

    /// An answer: written to the file at once. When that fails the answer still counts in this session.
    pub fn answer(&mut self, id: &str, ask: Ask, grade: Grade, how: How, clock: Clock) -> (State, std::io::Result<()>) {
        let _ = self.refresh();
        let s = self.after(id, ask, grade, clock);
        self.states.insert(id.to_string(), s);
        let r = self.add(&format!(
            "{{\"word\":{},\"at\":{},\"grade\":{},\"how\":\"{}\",{}}}\n",
            json::quote(id),
            clock.now,
            grade.number(),
            if how == How::Picked { "pick" } else { "think" },
            numbers(&s)
        ));
        // (second code review, F2: it was said, but the answer was lost when FastViewer closed)
        if r.is_err() {
            self.owed.insert(id.to_string(), s);
        } else {
            self.owed.remove(id);
            self.pay(id);
        }
        (s, r)
    }

    /// Takes back an answer that led to `was`: the word is again what it was before it (None = never asked). Nothing
    /// in the file is changed or removed, a line with the older state follows. An answer another window gave to the
    /// same word since then stays.
    pub fn undo(&mut self, id: &str, was: State, before: Option<State>) -> std::io::Result<()> {
        let _ = self.refresh();
        if self.states.get(id).is_some_and(|s| (s.answers, s.last) != (was.answers, was.last)) {
            return Ok(());
        }
        self.owed.remove(id);
        match before {
            Some(s) => {
                self.states.insert(id.to_string(), s);
                self.add(&format!("{{\"word\":{},\"undo\":true,{}}}\n", json::quote(id), numbers(&s)))
            }
            None => {
                self.states.remove(id);
                self.add(&format!("{{\"new\":{},\"undo\":true}}\n", json::quote(id)))
            }
        }
    }

    /// The answers a held file refused, now that it takes them again (as lines that say how the word stands).
    fn pay(&mut self, but: &str) {
        let owed = std::mem::take(&mut self.owed);
        for (id, s) in owed {
            // (another window asked the same word meanwhile: that answer counts)
            if id == but || self.states.get(&id).is_some_and(|now| now.answers > s.answers) {
                continue;
            }
            self.states.insert(id.clone(), s);
            if self.add(&format!("{{\"word\":{},\"undo\":true,{}}}\n", json::quote(&id), numbers(&s))).is_err() {
                self.owed.insert(id, s);
            }
        }
    }

    fn add(&mut self, line: &str) -> std::io::Result<()> {
        if let Some(d) = self.path.parent() {
            std::fs::create_dir_all(d)?;
        }
        let mut f = std::fs::OpenOptions::new().read(true).append(true).create(true).open(&self.path)?;
        // a last line without its end (a power cut): the new one must not be glued to it
        let mut text = String::new();
        if f.seek(SeekFrom::End(0))? > 0 {
            f.seek(SeekFrom::End(-1))?;
            let mut last = [0u8];
            f.read_exact(&mut last)?;
            if last[0] != b'\n' {
                text.push('\n');
            }
        }
        text.push_str(line);
        f.write_all(text.as_bytes())?;
        f.sync_data()
    }
}

fn numbers(s: &State) -> String {
    let ask = if s.ask == Ask::Gap { "gap" } else { "meaning" };
    format!("\"ask\":\"{ask}\",\"known\":{},\"day\":{},\"stability\":{:.5},\"difficulty\":{:.5},\"due\":{},\"answers\":{},\"missed\":{}", s.known, s.last, s.memory.stability, s.memory.difficulty, s.due, s.answers, s.missed)
}

fn line_state(l: &str) -> Option<(String, State)> {
    let j = json::parse(l)?;
    let n = |k: &str| j.num(k);
    let ask = match j.text("ask")?.as_str() {
        "meaning" => Ask::Meaning,
        "gap" => Ask::Gap,
        _ => return None,
    };
    let memory = Memory { stability: n("stability").filter(|s| *s > 0.0)?, difficulty: n("difficulty")?.clamp(1.0, 10.0) };
    Some((j.text("word")?, State { ask, known: n("known").unwrap_or(0.0) as u32, memory, last: n("day")? as i64, due: n("due")? as i64, answers: n("answers").unwrap_or(1.0) as u32, missed: n("missed").unwrap_or(0.0) as u32 }))
}
