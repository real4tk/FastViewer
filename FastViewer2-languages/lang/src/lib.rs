//! FastViewer 2.0's languages: American English (the default), Dutch and Russian.
//!
//! * Every text has a stable key in the catalog (`catalog\*.txt`, all three languages side by side).
//! * `t("menu.saveAs")` gives the text in the language in use; `tf` fills in `{placeholders}`; `tn` picks the plural
//!   form for a count (Russian: 1 файл, 2 файла, 5 файлов) and writes the count in the language's own way.
//! * `fmt::*` writes numbers, sizes, durations, dates and times the way each language writes them.
//! * `set(Choice)` switches the language at once: every later lookup gives the new language; nothing is cached
//!   outside the catalog, so the app only has to build its texts again (HANDOFF.md says where).
//! * `message(english)` turns a sentence made by the engine / captions / system crates (which stay English inside)
//!   into the language in use.
//!
//! No dependencies; nothing here draws, so it works on any thread.

pub mod catalog;
pub mod fmt;
mod message;
mod windows;

use std::borrow::Cow;
use std::sync::atomic::{AtomicU8, AtomicU32, Ordering};

pub use message::message;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
#[repr(u8)]
pub enum Lang {
    En = 0,
    Nl = 1,
    Ru = 2,
}

impl Lang {
    pub const ALL: [Lang; 3] = [Lang::En, Lang::Nl, Lang::Ru];
    /// The code used in the catalog and the settings line ("en", "nl", "ru").
    pub fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Nl => "nl",
            Lang::Ru => "ru",
        }
    }
    pub fn from_code(c: &str) -> Option<Lang> {
        match c.trim().to_ascii_lowercase().as_str() {
            "en" | "en-us" => Some(Lang::En),
            "nl" | "nl-nl" | "nl-be" => Some(Lang::Nl),
            "ru" | "ru-ru" => Some(Lang::Ru),
            _ => None,
        }
    }
    /// The locale name for DirectWrite's text formats (line breaking, font fallback) and Windows' own dialogs.
    pub fn locale(self) -> &'static str {
        match self {
            Lang::En => "en-US",
            Lang::Nl => "nl-NL",
            Lang::Ru => "ru-RU",
        }
    }
    /// The short name in "Like Windows (English)".
    pub fn short_name(self) -> &'static str {
        match self {
            Lang::En => "English",
            Lang::Nl => "Nederlands",
            Lang::Ru => "Русский",
        }
    }
    /// The language's name in that language: the language choice always shows these, so anyone can find their own.
    pub fn own_name(self) -> &'static str {
        match self {
            Lang::En => "English (United States)",
            Lang::Nl => "Nederlands",
            Lang::Ru => "Русский",
        }
    }
}

/// The Settings choice: follow Windows' display language (the default), or one language.
/// Settings line: `language=auto` (or no line), `language=en`, `language=nl`, `language=ru`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Choice {
    #[default]
    Windows,
    Fixed(Lang),
}

impl Choice {
    /// From the settings line's value; anything unknown is "follow Windows".
    pub fn parse(v: &str) -> Choice {
        Lang::from_code(v).map(Choice::Fixed).unwrap_or(Choice::Windows)
    }
    /// The settings line's value.
    pub fn value(self) -> &'static str {
        match self {
            Choice::Windows => "auto",
            Choice::Fixed(l) => l.code(),
        }
    }
    /// The language this choice means on this PC now.
    pub fn resolve(self) -> Lang {
        match self {
            Choice::Windows => windows::display_language(),
            Choice::Fixed(l) => l,
        }
    }
    /// Index in `choices()` (the drop-down's order).
    pub fn index(self) -> usize {
        match self {
            Choice::Windows => 0,
            Choice::Fixed(l) => 1 + l as usize,
        }
    }
    pub fn from_index(i: usize) -> Choice {
        match i {
            1..=3 => Choice::Fixed(Lang::ALL[i - 1]),
            _ => Choice::Windows,
        }
    }
}

/// The language drop-down's options, in the language in use: "Like Windows (Nederlands)", then each language by
/// its own name.
pub fn choices() -> Vec<String> {
    let mut v = vec![tf("set.language.windows", &[("lang", windows::display_language().short_name())])];
    v.extend(Lang::ALL.iter().map(|l| l.own_name().to_string()));
    v
}

static CURRENT: AtomicU8 = AtomicU8::new(0);
static GENERATION: AtomicU32 = AtomicU32::new(0);

/// The language in use.
pub fn lang() -> Lang {
    match CURRENT.load(Ordering::Acquire) {
        1 => Lang::Nl,
        2 => Lang::Ru,
        _ => Lang::En,
    }
}

/// Switches the language (at start-up from the settings line, and when the Settings choice changes). Returns the
/// language now in use. Takes effect at once for every thread's next lookup.
pub fn set(c: Choice) -> Lang {
    set_lang(c.resolve())
}

/// Switches to one language (tests; `set` for the Settings choice).
pub fn set_lang(l: Lang) -> Lang {
    // the language is stored before the generation moves: whoever sees the new generation (Acquire) also sees the
    // new language, so a cache keyed by generation() never holds old text under the new number
    if CURRENT.swap(l as u8, Ordering::AcqRel) != l as u8 {
        GENERATION.fetch_add(1, Ordering::Release);
    }
    l
}

/// Goes up by one every time the language changes: a cache of laid-out text can compare it.
pub fn generation() -> u32 {
    GENERATION.load(Ordering::Acquire)
}

/// The text for `key` in the language in use (English if that language has none; the key itself if the catalog
/// doesn't know it, so a missing entry shows up instead of an empty button).
pub fn t(key: &str) -> &'static str {
    t_in(lang(), key)
}

pub fn t_in(l: Lang, key: &str) -> &'static str {
    let c = catalog::catalog();
    match c.by_key.get(key) {
        Some(&i) => {
            let e = &c.entries[i];
            e.get(l).one.or(e.get(Lang::En).one).or(e.get(l).other).or(e.get(Lang::En).other).unwrap_or("")
        }
        None => leak_key(key),
    }
}

fn leak_key(key: &str) -> &'static str {
    // unknown keys are rare (a typo): keep one copy each so `t` can stay &'static
    use std::collections::HashSet;
    use std::sync::Mutex;
    static UNKNOWN: Mutex<Option<HashSet<&'static str>>> = Mutex::new(None);
    let mut g = UNKNOWN.lock().unwrap();
    let set = g.get_or_insert_with(HashSet::new);
    if let Some(&k) = set.get(key) {
        return k;
    }
    let k: &'static str = Box::leak(key.to_string().into_boxed_str());
    set.insert(k);
    k
}

/// The text whose English is `en`, in the language in use (`en` itself if the catalog doesn't have it). For the
/// few tables the app keeps as constants (menus, actions, sort names): they hold English, turned where drawn. When
/// two entries share an English text, the first in the catalog wins (they're the same words in that case).
pub fn tr<'a>(en: &'a str) -> &'a str {
    tr_in(lang(), en)
}

pub fn tr_in<'a>(l: Lang, en: &'a str) -> &'a str {
    use std::collections::HashMap;
    use std::sync::OnceLock;
    static BY_EN: OnceLock<HashMap<&'static str, usize>> = OnceLock::new();
    let c = catalog::catalog();
    let map = BY_EN.get_or_init(|| {
        let mut m = HashMap::new();
        for (i, e) in c.entries.iter().enumerate() {
            if matches!(e.kind, "msg" | "msgpart" | "words" | "unit" | "fmt" | "month" | "gram") || e.get(Lang::En).is_plural() {
                continue;
            }
            if let Some(t) = e.get(Lang::En).one {
                // a toast is always asked for by its key; when a toast and a menu item share their English ("Set as
                // desktop background": the action / it is done), the English text means the other one
                if e.kind == "toast" {
                    m.entry(t).or_insert(i);
                } else {
                    let old = m.insert(t, i);
                    if let Some(o) = old {
                        if c.entries[o].kind != "toast" {
                            m.insert(t, o);
                        }
                    }
                }
            }
        }
        m
    });
    match map.get(en) {
        Some(&i) => {
            let e = &c.entries[i];
            e.get(l).one.unwrap_or(en)
        }
        None => en,
    }
}

/// Like `tr`, for an English table whose words also mean something else elsewhere ("Normal" is a font weight and a
/// speed; "Delete" a menu item and a key): only entries whose key fits one of `keys` count, tried in order. A
/// pattern is a key's start ("weight.") or start and end around one '*' ("sort.*Short"). No match: `tr(en)`.
pub fn tr_from<'a>(keys: &[&str], en: &'a str) -> &'a str {
    tr_from_in(lang(), keys, en)
}

pub fn tr_from_in<'a>(l: Lang, keys: &[&str], en: &'a str) -> &'a str {
    let c = catalog::catalog();
    for pat in keys {
        let (start, end) = pat.split_once('*').unwrap_or((pat, ""));
        for e in c.entries.iter() {
            if e.key.starts_with(start) && e.key.ends_with(end) && e.key.len() >= start.len() + end.len() && e.get(Lang::En).one == Some(en) {
                if let Some(t) = e.get(l).one {
                    // (a pattern that ends in nothing must not take a "...Short" sibling: see sort.*)
                    if end.is_empty() && e.key.ends_with("Short") && pat.ends_with('.') {
                        continue;
                    }
                    return t;
                }
            }
        }
    }
    tr_in(l, en)
}

/// The English of a text shown in the language in use (`shown` itself if it isn't a catalog text): for the few
/// places that pick something by a row's label, like Settings' row icons.
pub fn english_of(shown: &str) -> &str {
    english_of_in(lang(), shown)
}

pub fn english_of_in(l: Lang, shown: &str) -> &str {
    if l == Lang::En {
        return shown;
    }
    use std::collections::HashMap;
    use std::sync::OnceLock;
    static BY_SHOWN: [OnceLock<HashMap<&'static str, &'static str>>; 3] = [OnceLock::new(), OnceLock::new(), OnceLock::new()];
    let map = BY_SHOWN[l as usize].get_or_init(|| {
        let c = catalog::catalog();
        let mut m = HashMap::new();
        for e in &c.entries {
            if let (Some(here), Some(en)) = (e.get(l).one, e.get(Lang::En).one) {
                m.entry(here).or_insert(en);
            }
        }
        m
    });
    map.get(shown).copied().unwrap_or(shown)
}

/// The text with its `{placeholders}` filled in.
pub fn tf(key: &str, args: &[(&str, &str)]) -> String {
    fill(t(key), args).into_owned()
}

pub fn tf_in(l: Lang, key: &str, args: &[(&str, &str)]) -> String {
    fill(t_in(l, key), args).into_owned()
}

/// The plural form for `n` (`{n}` is written in the language's own way), other placeholders filled in.
pub fn tn(key: &str, n: i64, args: &[(&str, &str)]) -> String {
    tn_in(lang(), key, n, args)
}

pub fn tn_in(l: Lang, key: &str, n: i64, args: &[(&str, &str)]) -> String {
    let c = catalog::catalog();
    let Some(&i) = c.by_key.get(key) else { return leak_key(key).to_string() };
    let e = &c.entries[i];
    let form = plural_form(l, n);
    let pick = |f: &catalog::Forms| -> Option<&'static str> {
        match form {
            Plural::One => f.one.or(f.other),
            Plural::Few => f.few.or(f.other).or(f.many),
            Plural::Many => f.many.or(f.other).or(f.few),
            Plural::Other => f.other.or(f.many),
        }
    };
    let text = pick(e.get(l)).or_else(|| {
        // a language without this entry: English, with English's rule
        let ef = e.get(Lang::En);
        if n == 1 { ef.one.or(ef.other) } else { ef.other.or(ef.one) }
    });
    let ns = fmt::int_in(l, n);
    let mut all: Vec<(&str, &str)> = vec![("n", &ns)];
    all.extend_from_slice(args);
    fill(text.unwrap_or(""), &all).into_owned()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Plural {
    One,
    Few,
    Many,
    Other,
}

/// CLDR's cardinal rules for whole numbers. English and Dutch: 1 = one, else other. Russian: 1, 21, 31... (not 11)
/// = one; 2-4, 22-24... (not 12-14) = few; the rest = many.
pub fn plural_form(l: Lang, n: i64) -> Plural {
    let n = n.unsigned_abs();
    match l {
        Lang::En | Lang::Nl => {
            if n == 1 {
                Plural::One
            } else {
                Plural::Other
            }
        }
        Lang::Ru => {
            let (m10, m100) = (n % 10, n % 100);
            if m10 == 1 && m100 != 11 {
                Plural::One
            } else if (2..=4).contains(&m10) && !(12..=14).contains(&m100) {
                Plural::Few
            } else {
                Plural::Many
            }
        }
    }
}

/// A reason as a sentence of its own ("Couldn't save. The disk is full."): a capital, a full stop, and without
/// Rust's "(os error 32)" (24 Dec 2026: "Couldn't save: the disk is full (os error 112)").
fn sentence(why: &str) -> String {
    let mut s = why.trim();
    if let Some(p) = s.rfind(" (os error ") {
        if s.ends_with(')') {
            s = s[..p].trim_end();
        }
    }
    let mut c = s.chars();
    let mut out: String = match c.next() {
        // (a file's name keeps its own letters)
        Some(f) if !s.split_whitespace().next().is_some_and(|w| w.trim_end_matches(['.', ',']).contains(['.', '\\', '/'])) => f.to_uppercase().chain(c).collect(),
        _ => s.to_string(),
    };
    if !out.is_empty() && !out.ends_with(['.', '!', '?', '\u{2026}']) {
        out.push('.');
    }
    out
}

#[cfg(test)]
#[test]
fn a_reason_is_a_sentence() {
    let f = |w: &str| fill("Couldn't save. {why}", &[("why", w)]).into_owned();
    assert_eq!(f("the file is read-only"), "Couldn't save. The file is read-only.");
    assert_eq!(f("The disk is full. (os error 112)"), "Couldn't save. The disk is full.");
    assert_eq!(f("photo.jpg is gone"), "Couldn't save. photo.jpg is gone.");
    assert_eq!(fill("Couldn't save ({why}).", &[("why", "no room")]), "Couldn't save (no room).");
}

/// Fills `{name}` placeholders (unknown ones stay as they are, so a mistake is visible).
pub fn fill<'a>(text: &'a str, args: &[(&str, &str)]) -> Cow<'a, str> {
    if !text.contains('{') || args.is_empty() {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + 32);
    let mut rest = text;
    while let Some(p) = rest.find('{') {
        out.push_str(&rest[..p]);
        let after = &rest[p + 1..];
        match after.find('}') {
            Some(q) => {
                let name = &after[..q];
                match args.iter().find(|(k, _)| *k == name) {
                    Some((k, v)) if matches!(*k, "why" | "e" | "message") && out.ends_with(". ") => out.push_str(&sentence(v)),
                    Some((_, v)) => out.push_str(v),
                    None => {
                        out.push('{');
                        out.push_str(name);
                        out.push('}');
                    }
                }
                rest = &after[q + 1..];
            }
            None => {
                out.push_str(&rest[p..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    Cow::Owned(out)
}

/// The placeholder names in a text, in order ("{name} of {n}" -> ["name", "n"]).
pub fn placeholders(text: &str) -> Vec<&str> {
    let mut v = Vec::new();
    let mut rest = text;
    while let Some(p) = rest.find('{') {
        let after = &rest[p + 1..];
        let Some(q) = after.find('}') else { break };
        v.push(&after[..q]);
        rest = &after[q + 1..];
    }
    v
}

/// The text with its first letter lowered ("Making GIF" -> "making GIF"), for a step shown inside a sentence; a
/// capital stays when the second letter is one too ("GIF maken", "MP4", "HEVC").
pub fn lower_first(s: &str) -> String {
    let mut c = s.chars();
    let Some(f) = c.next() else { return String::new() };
    if c.clone().next().is_some_and(char::is_uppercase) {
        return s.to_string();
    }
    f.to_lowercase().collect::<String>() + c.as_str()
}

/// Settings search: the words for a row in the language in use plus English, so a search in either finds it.
pub fn search_words(key: &str) -> String {
    let here = t(key);
    let en = t_in(Lang::En, key);
    if here == en { here.to_string() } else { format!("{here} {en}") }
}

#[cfg(test)]
mod tests;
