//! A session: about ten words, stopped whenever one likes (every answer is in the file already).
use crate::card::Card;
use crate::progress::{Ask, Grade, How, Progress, State};
use crate::words::SavedWord;
use crate::{Clock, Rng, fsrs};
use std::collections::VecDeque;

pub const SIZE: usize = 10;
/// With more words due than fit, this many places still go to words never asked, so new ones are not kept waiting.
const NEW_AT_LEAST: usize = 2;
/// A missed word comes back after this many others, and at most this often.
const BACK_AFTER: usize = 3;
const BACK_AT_MOST: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pick {
    /// The words that are due and the ones never asked.
    Due,
    /// Nothing is due but one wants to practise: the ones that would come back soonest.
    Early,
}

#[derive(Clone, Debug)]
pub(crate) struct Item {
    pub(crate) card: Card,
    pub(crate) ask: Ask,
    word: usize,
    /// Times missed in this session.
    missed: u32,
}

/// A word's place in the session's summary.
#[derive(Clone, Debug, PartialEq)]
pub struct Done {
    pub card: Card,
    pub missed: u32,
    /// Days until it comes back (0 = next session).
    pub days: i64,
}

pub struct Session {
    words: Vec<SavedWord>,
    pub(crate) queue: VecDeque<Item>,
    done: Vec<Done>,
    total: usize,
    seed: u64,
    /// Words answered at least once, not finished yet: they are in the summary when one stops.
    asked: usize,
    /// How it all was before the last answer (`undo`).
    before: Option<Before>,
}

struct Before {
    queue: VecDeque<Item>,
    done: Vec<Done>,
    asked: usize,
    id: String,
    /// What the answer made of the word, and what it was.
    was: State,
    old: Option<State>,
}

/// Its day has come; or it was answered in the future, while the PC's clock was wrong (it stayed away for years: second code
/// review, F7).
fn is_due(s: &State, today: i64) -> bool {
    s.due <= today || s.last > today + 1
}

/// How many words could be asked now (due or never asked).
pub fn waiting(words: &[SavedWord], p: &Progress, clock: Clock) -> usize {
    let today = clock.day();
    words.iter().filter(|w| p.state(&w.id()).is_none_or(|s| is_due(s, today)) && Card::new(w).is_some()).count()
}

/// Days until the first word is due again (None: no words at all).
pub fn next_in(words: &[SavedWord], p: &Progress, clock: Clock) -> Option<i64> {
    words.iter().filter(|w| Card::new(w).is_some()).map(|w| p.state(&w.id()).map(|s| if is_due(s, clock.day()) { 0 } else { s.due - clock.day() }).unwrap_or(0)).min()
}

impl Session {
    pub fn plan(words: &[SavedWord], p: &Progress, clock: Clock, pick: Pick, size: usize) -> Session {
        let today = clock.day();
        let state = |i: &usize| p.state(&words[*i].id()).copied();
        let ok: Vec<usize> = (0..words.len()).filter(|&i| Card::new(&words[i]).is_some()).collect();
        let chance = |s: &State| fsrs::recall(s.memory, today - s.last);
        let mut asked: Vec<(usize, State)> = ok.iter().filter_map(|i| state(i).map(|s| (*i, s))).collect();
        let new: Vec<usize> = ok.iter().copied().filter(|i| state(i).is_none()).collect();
        let mut take: Vec<usize> = match pick {
            Pick::Due => {
                asked.retain(|(_, s)| is_due(s, today));
                // the likeliest to be forgotten first
                asked.sort_by(|a, b| chance(&a.1).total_cmp(&chance(&b.1)));
                let due = asked.len().min(size - new.len().min(NEW_AT_LEAST).min(size));
                asked.iter().map(|a| a.0).take(due).chain(new.iter().copied().take(size - due)).collect()
            }
            Pick::Early => {
                asked.sort_by_key(|(_, s)| (s.due, s.last));
                asked.iter().map(|a| a.0).chain(new).take(size).collect()
            }
        };
        let seed = clock.now as u64;
        Rng::new(seed).shuffle(&mut take);
        let queue: VecDeque<Item> = take.into_iter().filter_map(|i| Card::new(&words[i]).map(|card| Item { card, ask: state(&i).map(|s| s.next()).unwrap_or(Ask::Meaning), word: i, missed: 0 })).collect();
        Session { words: words.to_vec(), total: queue.len(), queue, done: Vec::new(), seed, asked: 0, before: None }
    }

    /// The card to show; None = the session is over.
    pub fn card(&self) -> Option<&Card> {
        self.queue.front().map(|i| &i.card)
    }
    /// What it asks.
    pub fn ask(&self) -> Ask {
        self.queue.front().map(|i| i.ask).unwrap_or(Ask::Meaning)
    }
    /// The four to pick from, and which is right: meanings, or words for a gap. None for a word saved without a
    /// meaning: its line can only be thought about.
    pub fn choices(&self) -> Option<(Vec<String>, usize)> {
        let i = self.queue.front()?;
        let (own, seed) = (&self.words[i.word], self.seed + i.missed as u64);
        match i.ask {
            Ask::Meaning => i.card.meanings(own, &self.words, seed),
            Ask::Gap => Some(i.card.choices(own, &self.words, seed)),
        }
    }
    /// The card was missed before in this session.
    pub fn again(&self) -> bool {
        self.queue.front().is_some_and(|i| i.missed > 0)
    }
    /// Words finished, and words in the session.
    pub fn place(&self) -> (usize, usize) {
        (self.done.len(), self.total)
    }
    pub fn anything_answered(&self) -> bool {
        self.asked > 0
    }

    /// The answer to the card on screen; the next card follows. Returns whether it could be written to the file.
    pub fn answer(&mut self, p: &mut Progress, grade: Grade, how: How, clock: Clock) -> std::io::Result<()> {
        if self.queue.is_empty() {
            return Ok(());
        }
        let (queue, done, asked) = (self.queue.clone(), self.done.clone(), self.asked);
        let mut i = self.queue.pop_front().unwrap();
        let _ = p.refresh();
        let old = p.state(&i.card.id).copied();
        let (s, wrote) = p.answer(&i.card.id, i.ask, grade, how, clock);
        self.before = Some(Before { queue, done, asked, id: i.card.id.clone(), was: s, old });
        self.asked += 1;
        if grade == Grade::Missed {
            i.missed += 1;
            i.ask = Ask::Meaning; // (a word that didn't come to mind: first what it means again)
            if i.missed <= BACK_AT_MOST {
                self.queue.insert(BACK_AFTER.min(self.queue.len()), i);
                return wrote;
            }
        }
        self.done.push(Done { days: (s.due - clock.day()).max(0), card: i.card, missed: i.missed });
        wrote
    }

    /// The word whose answer can be taken back: the last one answered.
    pub fn can_undo(&self) -> Option<&Card> {
        self.before.as_ref().and_then(|b| b.queue.front()).map(|i| &i.card)
    }
    /// No way back from here on.
    pub fn no_undo(&mut self) {
        self.before = None;
    }
    /// Takes the last answer back: its card is on screen again, and the word and the session are what they were.
    pub fn undo(&mut self, p: &mut Progress) -> std::io::Result<()> {
        let Some(b) = self.before.take() else { return Ok(()) };
        (self.queue, self.done, self.asked) = (b.queue, b.done, b.asked);
        p.undo(&b.id, b.was, b.old)
    }

    /// Every word answered in this session, the missed ones first (also one still waiting to come back).
    pub fn summary(&self) -> Vec<Done> {
        let mut v = self.done.clone();
        v.extend(self.queue.iter().filter(|i| i.missed > 0).map(|i| Done { card: i.card.clone(), missed: i.missed, days: 0 }));
        v.sort_by_key(|d| std::cmp::Reverse(d.missed));
        v
    }
}
