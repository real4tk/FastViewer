//! The four meanings of a meaning card: the right one, and three of the same kind of word that are clearly something
//! else. Some come from the other saved words, the rest from glosses.txt (written by tools/near.py), where every meaning
//! has the words it is too close to: those the dictionary gives together with it for one Russian word (tools/check.py
//! measures it: 6 in 1000 wrong ones are close in English, 4 in 1000 in Dutch, and most of those only by the letter).
use crate::card::{Card, tokens};
use crate::words::{SavedWord, key};
use crate::{Rng, hash};
use std::collections::HashSet;
use std::sync::OnceLock;

/// A button's text: this many meanings, and no single one longer than this when there is a shorter one.
const PIECES: usize = 2;
const LONG: usize = 28;
/// Wrong ones from the other saved words, at most: three known words would give the new one away.
const SAVED: usize = 2;

struct Gloss {
    kind: &'static str,
    pieces: Vec<String>,
    own: HashSet<String>,
    near: HashSet<String>,
}

/// English, Dutch.
fn glosses(dutch: bool) -> &'static [Gloss] {
    static ALL: OnceLock<[Vec<Gloss>; 2]> = OnceLock::new();
    &ALL.get_or_init(|| {
        let read = |nl: bool| {
            include_str!("glosses.txt").lines().filter(|l| !l.starts_with('#')).filter_map(|l| {
                let f: Vec<&'static str> = l.split('|').collect();
                let (text, near) = (*f.get(1 + nl as usize)?, *f.get(3 + nl as usize)?);
                Some(Gloss { kind: f[0], pieces: text.split(", ").map(String::from).collect(), own: stems(text, nl), near: stems(near, nl) })
            }).collect()
        };
        [read(false), read(true)]
    })[dutch as usize]
}

/// A meaning without what stands in brackets, by its senses (";") and their synonyms (",").
fn senses(meaning: &str) -> Vec<Vec<String>> {
    let (mut t, mut deep) = (String::new(), 0);
    for c in meaning.chars() {
        match c {
            '(' | '[' => deep += 1,
            ')' | ']' => deep = (deep - 1).max(0),
            c if deep == 0 => t.push(c),
            _ => {}
        }
    }
    let foreign = |p: &str| p.chars().any(|c| ('\u{400}'..='\u{4ff}').contains(&c));
    t.split(';').map(|s| {
        let mut v: Vec<String> = Vec::new();
        for p in s.split(',').map(|p| p.split_whitespace().collect::<Vec<_>>().join(" ")) {
            if !p.is_empty() && !foreign(&p) && !v.contains(&p) {
                v.push(p);
            }
        }
        v
    }).filter(|v| !v.is_empty()).collect()
}

/// Words that say nothing about what is meant.
const EMPTY: &[&str] = &[
    "to", "the", "a", "an", "of", "in", "on", "at", "by", "for", "from", "with", "and", "or", "be", "is", "am", "are", "was", "were", "it", "its", "one", "one's", "oneself", "something", "someone", "somebody", "up", "out", "off",
    "into", "get", "got", "go", "make", "do", "did", "have", "has", "had", "give", "take", "put", "not", "no", "as", "so", "that", "this", "what", "who", "which", "kind", "sort", "type", "very", "you", "your", "he", "she", "his", "her", "him", "they",
    "them", "we", "us", "my", "me", "i", "de", "het", "een", "van", "op", "aan", "bij", "met", "en", "of", "zijn", "is", "iets", "iemand", "zich", "te", "om", "voor", "uit", "af", "door", "naar", "niet", "geen", "als", "dat", "dit", "die", "wat", "wie", "worden",
    "hebben", "doen", "maken", "gaan", "ik", "je", "jij", "hij", "zij", "ze", "we", "wij", "mijn", "er",
];

/// Without its ending, so "worried" finds "to worry" and "gewerkt" finds "werken". Rough: only ever used to find that
/// two texts may be about the same thing.
fn stem(w: &str, dutch: bool) -> String {
    let mut s = w;
    if dutch {
        s = s.strip_prefix("ge").filter(|r| r.chars().count() >= 4).unwrap_or(s);
    }
    let ends: &[&str] = if dutch { &["ende", "den", "ten", "en", "de", "te", "e", "t", "d", "s"] } else { &["ingly", "ing", "ied", "ies", "ed", "es", "ly", "en", "s", "e", "y"] };
    let s = ends.iter().find_map(|e| s.strip_suffix(e).filter(|r| r.chars().count() >= 3)).unwrap_or(s);
    // "mess" and "messed", "stoppen" and "stop", "maken" and "maak"
    let mut o: Vec<char> = Vec::new();
    for c in s.chars() {
        if o.last() != Some(&c) {
            o.push(c);
        }
    }
    o.into_iter().collect()
}

fn stems(text: &str, dutch: bool) -> HashSet<String> {
    let t = text.to_lowercase().replace('’', "'");
    t.split(|c: char| !c.is_alphabetic() && c != '\'').filter(|w| w.chars().count() > 1 && !EMPTY.contains(w)).map(|w| stem(w, dutch)).collect()
}

/// What stands on the button for this meaning: the sense its line was translated with, or a word of each of the first
/// senses when that can't be told.
fn short(meaning: &str, line_tr: &str, dutch: bool) -> Vec<String> {
    let all = senses(meaning);
    let said = stems(line_tr, dutch);
    let mut out: Vec<String> = Vec::new();
    let mut add = |p: &String| {
        if out.len() < PIECES && !out.contains(p) {
            out.push(p.clone());
        }
    };
    let fits = |p: &String| !stems(p, dutch).is_disjoint(&said);
    if let Some(s) = all.iter().find(|s| s.iter().any(fits)) {
        s.iter().filter(|p| fits(p)).chain(s.iter().filter(|p| p.chars().count() <= LONG)).for_each(&mut add);
    } else {
        let brief = |s: &Vec<String>| s.iter().find(|p| p.chars().count() <= LONG).cloned();
        let first: Vec<String> = all.iter().filter_map(brief).collect();
        if all.len() > 1 {
            first.iter().for_each(&mut add);
        } else {
            all.iter().flatten().filter(|p| p.chars().count() <= LONG).for_each(&mut add);
        }
        // (nothing but long explanations: the first)
        if let Some(p) = all.iter().flatten().next().filter(|_| first.is_empty()) {
            add(p);
        }
    }
    out
}

/// fvdict's "noun, feminine" as one of the kinds of glosses.txt.
fn kind(k: &str, meaning: &str) -> &'static str {
    match k.split([',', ' ']).next().unwrap_or("") {
        "noun" | "proper" | "name" | "abbreviation" => "noun",
        "verb" => "verb",
        "adjective" | "participle" | "short" => "adjective",
        "adverb" | "predicative" => "adverb",
        "preposition" | "postposition" => "preposition",
        "conjunction" => "conjunction",
        "pronoun" | "determiner" => "pronoun",
        "number" | "numeral" => "number",
        "interjection" | "phrase" => "interjection",
        "particle" => "particle",
        _ if meaning.starts_with("to ") => "verb",
        _ => "noun",
    }
}

impl Card {
    /// Four meanings to pick from, in the language of the word's own, and which one is right. None when the word was
    /// saved without one.
    pub fn meanings(&self, own: &SavedWord, all: &[SavedWord], seed: u64) -> Option<(Vec<String>, usize)> {
        let dutch = self.meaning_lang == "nl";
        let right = short(&self.meaning, &self.line_tr, dutch);
        if right.is_empty() {
            return None;
        }
        let mut rng = Rng::new(seed ^ hash(&self.id) ^ 0x6d65_616e);
        let my_kind = kind(&self.kind, &self.meaning);
        let words: HashSet<String> = stems(&self.meaning, dutch);
        let pieces: HashSet<String> = senses(&self.meaning).concat().iter().map(|p| p.to_lowercase()).collect();
        let said = stems(&self.line_tr, dutch);
        let list = glosses(dutch);
        // (two meanings that are both close to one thing may be close to each other)
        let around = |s: &HashSet<String>| -> HashSet<usize> { list.iter().enumerate().filter(|(_, g)| !s.is_disjoint(&g.own) || !s.is_disjoint(&g.near)).map(|(i, _)| i).collect() };
        let mine = around(&stems(&right.join(" "), dutch));
        // (small words are nearly always close to each other)
        let big = matches!(my_kind, "noun" | "verb" | "adjective" | "adverb");

        let mut out: Vec<(Vec<String>, HashSet<String>)> = Vec::new();
        let mut take = |p: Vec<String>, s: HashSet<String>, most: usize| {
            let new = out.len() < most && out.iter().all(|(q, t)| t.is_disjoint(&s) && *q != p);
            if new {
                out.push((p, s));
            }
        };
        // the other saved words, not one of the same line
        let line: Vec<String> = tokens(&self.line).iter().map(|t| key(&self.line[t.0..t.1])).collect();
        let mut others: Vec<&SavedWord> = all.iter().filter(|w| big && w.id() != self.id && key(&w.lemma) != key(&own.lemma) && w.meaning_lang == self.meaning_lang && kind(&w.kind, &w.meaning) == my_kind).collect();
        rng.shuffle(&mut others);
        for w in others.into_iter().take(100) {
            let s = stems(&w.meaning, dutch);
            let same_line = line.contains(&key(&w.lemma)) || line.contains(&key(&w.word)) || !self.file.is_empty() && w.file == self.file && w.at == self.at;
            let same = senses(&w.meaning).concat().iter().any(|p| pieces.contains(&p.to_lowercase()));
            let p = short(&w.meaning, &w.line_tr, dutch);
            // (also none nobody would put on a button: "what kind/type of", "word!")
            let plain = p.iter().all(|p| p.chars().count() <= LONG && p.chars().all(|c| c.is_alphabetic() || matches!(c, ' ' | '\'' | '-')));
            if plain && !p.is_empty() && !same && !same_line && s.is_disjoint(&words) && s.is_disjoint(&said) && around(&stems(&p.join(" "), dutch)).is_disjoint(&mine) {
                take(p, s, SAVED);
            }
        }
        // the everyday ones; if that leaves too few (small words are often close), first the nearer, then other kinds
        let mut order: Vec<usize> = (0..list.len()).collect();
        rng.shuffle(&mut order);
        for (same_kind, strict) in [(true, true), (true, false), (false, true)] {
            for g in order.iter().map(|&i| &list[i]).filter(|g| (g.kind == my_kind) == same_kind) {
                let same = g.pieces.iter().any(|p| pieces.contains(p)) || !g.own.is_disjoint(&words) || !g.own.is_disjoint(&said);
                if !same && (!strict || g.near.is_disjoint(&words)) {
                    take(g.pieces.iter().take(right.len()).cloned().collect(), g.own.clone(), 3);
                }
            }
        }
        let mut out: Vec<String> = out.into_iter().map(|(p, _)| p.join(", ")).collect();
        let at = rng.below(out.len() + 1);
        out.insert(at, right.join(", "));
        Some((out, at))
    }
}
