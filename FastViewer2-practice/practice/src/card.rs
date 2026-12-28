//! One card: the line, the line with the word blanked out, the answer, the four words for the gap (the four meanings
//! are in meanings.rs), and which piece of the video to play.
use crate::words::{SavedWord, key, plain};
use crate::{Rng, common};

/// Shown where the word was. Always equally long: its length must not give the word away.
pub const BLANK: &str = "_____";

#[derive(Clone, Debug, PartialEq)]
pub enum Prompt {
    /// The line it was saved in, with BLANK in place of the word.
    Line(String),
    /// The word was not found in its line (or there is none): the meaning is asked instead.
    Meaning(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    pub id: String,
    /// What the gap card shows (`Ask::Gap`); the meaning card has the whole `line`, or `shown()` without one.
    pub prompt: Prompt,
    /// The answer as it stands in the line, with its stress mark ("смотре́л").
    pub word: String,
    /// The base form with its stress mark, when it is another form than `word`.
    pub base: Option<String>,
    /// fvdict's own words ("verb, imperfective"); the app translates the parts it knows.
    pub kind: String,
    pub meaning: String,
    pub meaning_lang: String,
    /// The whole line ("" when there is none), and where the word stands in it: UTF-16 (start, length), what
    /// `Ui::marks` wants.
    pub line: String,
    pub marks: Vec<(u32, u32)>,
    /// The line's translation as it was saved ("" = none).
    pub line_tr: String,
    pub file: String,
    pub at: f64,
}

/// The words of a line as 1.34 and fvdict count them: runs of letters (and accents), joined by - ' ’ . Byte ranges.
pub fn tokens(s: &str) -> Vec<(usize, usize)> {
    let letter = |c: char| c.is_alphabetic() || ('\u{300}'..='\u{36f}').contains(&c);
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut from: Option<usize> = None;
    let mut it = s.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        if letter(c) {
            from.get_or_insert(i);
            continue;
        }
        let joins = matches!(c, '-' | '\'' | '’') && from.is_some() && it.peek().is_some_and(|(_, n)| letter(*n));
        if !joins && let Some(f) = from.take() {
            out.push((f, i));
        }
    }
    if let Some(f) = from {
        out.push((f, s.len()));
    }
    out
}

fn cyrillic(s: &str) -> bool {
    s.chars().any(|c| ('\u{400}'..='\u{4ff}').contains(&c))
}

/// Tags out ({\an8}, <i>), line breaks to spaces except where another person starts to speak ("- ...").
fn tidy(s: &str) -> String {
    let mut t = String::new();
    let mut skip = None;
    for c in s.chars() {
        match (skip, c) {
            (None, '<') => skip = Some('>'),
            (None, '{') => skip = Some('}'),
            (Some(e), c) if c == e => skip = None,
            (None, c) => t.push(c),
            _ => {}
        }
    }
    if skip.is_some() {
        t = s.to_string(); // (a lone "<" is text)
    }
    let mut o = String::new();
    for l in t.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|l| !l.is_empty()) {
        if !o.is_empty() {
            o.push(if l.starts_with(['-', '–', '—']) { '\n' } else { ' ' });
        }
        o.push_str(&l);
    }
    o
}

/// The Russian line and its translation. A subtitle file with both languages in one line ("Да.\nYes.") saved them
/// together: the rows without a Cyrillic letter are the translation then, and must not stand on the question.
fn split_line(w: &SavedWord) -> (String, String) {
    let rows: Vec<&str> = w.line.lines().collect();
    let (ru, other): (Vec<&str>, Vec<&str>) = rows.iter().partition(|r| cyrillic(r));
    let words = |v: &[&str]| v.iter().any(|r| r.chars().any(char::is_alphabetic));
    if w.lang == "ru" && !ru.is_empty() && words(&other) {
        let tr = if w.line_tr.trim().is_empty() { other.join("\n") } else { w.line_tr.clone() };
        return (tidy(&ru.join("\n")), tidy(&tr));
    }
    (tidy(&w.line), tidy(&w.line_tr))
}

impl Card {
    /// The word by itself: its base form.
    pub fn shown(&self) -> &str {
        self.base.as_deref().unwrap_or(&self.word)
    }

    /// None when there is nothing to ask with (no line with the word in it, and no meaning).
    pub fn new(w: &SavedWord) -> Option<Card> {
        let (line, line_tr) = split_line(w);
        let toks = tokens(&line);
        let at_key = |k: &str| -> Vec<(usize, usize)> { toks.iter().copied().filter(|t| !k.is_empty() && key(&line[t.0..t.1]) == k).collect() };
        // the form that was clicked; else its base form; else any of its forms
        let mut hits = at_key(&key(&w.word));
        if hits.is_empty() {
            hits = at_key(&key(&w.lemma));
        }
        if hits.is_empty() {
            let forms: Vec<String> = w.forms.iter().map(|f| key(f)).collect();
            if let Some(t) = toks.iter().find(|t| forms.contains(&key(&line[t.0..t.1]))) {
                hits = at_key(&key(&line[t.0..t.1]));
            }
        }
        let shown = if w.shown.is_empty() { w.lemma.clone() } else { w.shown.clone() };
        let (prompt, word, marks) = if let Some(h) = hits.first() {
            let mut q = String::new();
            let mut from = 0;
            for (a, b) in &hits {
                q.push_str(&line[from..*a]);
                q.push_str(BLANK);
                from = *b;
            }
            q.push_str(&line[from..]);
            let marks = hits.iter().map(|(a, b)| (line[..*a].encode_utf16().count() as u32, line[*a..*b].encode_utf16().count() as u32)).collect();
            let there = &line[h.0..h.1];
            // with the stress mark: from the saved form, or the base form when that is what stands there
            let word = [&w.word, &shown].into_iter().find(|s| key(s) == key(there)).cloned().unwrap_or_else(|| there.to_string());
            (Prompt::Line(q), word, marks)
        } else {
            if w.meaning.trim().is_empty() {
                return None;
            }
            (Prompt::Meaning(w.meaning.clone()), shown.clone(), Vec::new())
        };
        // a capital only because the line starts with it is not part of the word
        let word = if starts_upper(&w.lemma) { word } else { lower_first(&word) };
        Some(Card {
            id: w.id(),
            prompt,
            base: (key(&word) != key(&shown)).then_some(shown),
            word,
            kind: w.kind.clone(),
            meaning: w.meaning.clone(),
            meaning_lang: w.meaning_lang.clone(),
            line,
            marks,
            line_tr,
            file: w.file.clone(),
            at: w.at,
        })
    }

    /// The four words for the gap, without stress marks (those belong to the answer), and which one is right. Wrong ones come
    /// from the other saved words first, then from everyday words; as alike as possible (kind, ending, length), never a
    /// form of the word itself, a word that means the same, or one that stands in the line.
    pub fn choices(&self, own: &SavedWord, all: &[SavedWord], seed: u64) -> (Vec<String>, usize) {
        let mut rng = Rng::new(seed ^ crate::hash(&self.id));
        let right = plain(&self.word);
        let upper = starts_upper(&right);
        let pos = |k: &str| k.split([',', ' ']).next().unwrap_or("").to_string();
        let (my_pos, my_key) = (pos(&self.kind), key(&right));
        let mut never: Vec<String> = own.forms.iter().map(|f| key(f)).collect();
        never.extend([my_key.clone(), key(&own.lemma)]);
        never.extend(tokens(&self.line).iter().map(|t| key(&self.line[t.0..t.1])));
        let means = |m: &str| -> Vec<String> { m.split([';', ',']).map(|p| p.trim().trim_start_matches("to ").to_lowercase()).filter(|p| !p.is_empty()).collect() };
        let mine = means(&self.meaning);
        let mut pool: Vec<(f64, String, String)> = Vec::new();
        let mut add = |form: &str, lemma: &str, p: &str, bonus: f64, rng: &mut Rng| {
            let form = plain(form);
            let k = key(&form);
            if k.is_empty() || never.contains(&k) || never.contains(&key(lemma)) || form.contains(' ') {
                return;
            }
            let tail = my_key.chars().rev().zip(k.chars().rev()).take_while(|(a, b)| a == b).count().min(3) as f64;
            let len = (my_key.chars().count() as f64 - k.chars().count() as f64).abs().min(6.0);
            let score = if p == my_pos { 3.0 } else { 0.0 } + tail - 0.3 * len + bonus + 1.5 * rng.unit();
            pool.push((score, if upper { upper_first(&form) } else { lower_first(&form) }, key(lemma)));
        };
        for w in all.iter().filter(|w| w.id() != self.id && !means(&w.meaning).iter().any(|m| mine.contains(m))) {
            add(if w.word.is_empty() { &w.lemma } else { &w.word }, &w.lemma, &pos(&w.kind), 0.7, &mut rng);
        }
        for (form, lemma, p) in common::WORDS {
            add(form, lemma, p, 0.0, &mut rng);
        }
        pool.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut out: Vec<(String, String)> = Vec::new();
        for (_, form, lemma) in pool {
            if out.len() < 3 && !out.iter().any(|(f, l)| *l == lemma || key(f) == key(&form)) {
                out.push((form, lemma));
            }
        }
        let mut out: Vec<String> = out.into_iter().map(|(f, _)| f).collect();
        let at = rng.below(out.len() + 1);
        out.insert(at, right);
        (out, at)
    }
}

fn starts_upper(s: &str) -> bool {
    s.chars().next().is_some_and(char::is_uppercase)
}
fn upper_first(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}
fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_lowercase().chain(c).collect()).unwrap_or_default()
}

/// The piece of the video to play: from a moment before the line to just after it. `line_end` = the subtitle's own end
/// when its file was found; else guessed from how much there is to say.
pub fn scene(at: f64, line_end: Option<f64>, line: &str) -> (f64, f64) {
    let from = (at - 1.5).max(0.0);
    let said = (1.0 + line.chars().count() as f64 / 13.0).clamp(2.0, 8.0);
    let to = line_end.filter(|e| *e > at + 0.2 && *e < at + 30.0).unwrap_or(at + said);
    (from, (to + 0.6).min(from + 14.0))
}
