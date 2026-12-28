// Sentences made inside the engine, captions and system crates stay English there (they are shared, tested and
// logged in English). `message()` turns such a sentence into the language in use, using the catalog's `msg`
// entries: an exact sentence, or a pattern with {placeholders} whose filled-in parts are turned too
// ("Couldn't {what}: {shown}." with {shown} = "the file is damaged or incomplete"). A sentence it doesn't know
// stays as it is (English), so nothing is ever lost.
//
// * A msg entry with plural forms ("en.one {n} error ..." / "en.other {n} errors ...") matches either English form;
//   the count in {n} picks the form in the other language.
// * A placeholder named n or num... that holds an English number ("1.5", "1,234") is written the language's way.
// * kind msgpart: an exact one works anywhere; a pattern one only inside a bigger sentence.
// * A filled-in part that is a size ("3 MB", "1.5 MB", "850 KB", "512 bytes") or the system's day words
//   ("30 Nov at 14:05") is written the language's way too.
use std::collections::HashMap;
use std::sync::OnceLock;

use crate::catalog::{Forms, catalog};
use crate::{Lang, Plural, fill, fmt, lang, plural_form};

struct Pattern {
    entry: usize,
    /// literal, placeholder, literal, placeholder, ..., literal (always one more literal than placeholders)
    lits: Vec<&'static str>,
    names: Vec<&'static str>,
}

struct Index {
    exact: HashMap<&'static str, usize>,
    patterns: Vec<Pattern>,
}

fn index() -> &'static Index {
    static I: OnceLock<Index> = OnceLock::new();
    I.get_or_init(|| {
        let c = catalog();
        let mut exact = HashMap::new();
        let mut patterns = Vec::new();
        for (i, e) in c.entries.iter().enumerate() {
            if !e.kind.starts_with("msg") {
                continue;
            }
            let f = e.get(Lang::En);
            for en in [f.one, f.other].into_iter().flatten() {
                if !en.contains('{') {
                    exact.entry(en).or_insert(i);
                    continue;
                }
                let mut lits = Vec::new();
                let mut names = Vec::new();
                let mut rest = en;
                while let Some(p) = rest.find('{') {
                    let Some(q) = rest[p..].find('}') else { break };
                    lits.push(&rest[..p]);
                    names.push(&rest[p + 1..p + q]);
                    rest = &rest[p + q + 1..];
                }
                lits.push(rest);
                patterns.push(Pattern { entry: i, lits, names });
            }
        }
        // the most specific first (most fixed text)
        patterns.sort_by_key(|p| std::cmp::Reverse(p.lits.iter().map(|l| l.len()).sum::<usize>()));
        Index { exact, patterns }
    })
}

/// The sentence in the language in use (as it is when English is in use or the sentence is unknown).
pub fn message(en: &str) -> String {
    message_in(lang(), en)
}

pub fn message_in(l: Lang, en: &str) -> String {
    if l == Lang::En {
        return en.to_string();
    }
    turn(l, en, 0, None).unwrap_or_else(|| en.to_string())
}

/// The placeholders whose filled-in part is itself a sentence or a known part (a reason, a step, a list of file
/// types, a size, a day). Every other one ({name}, {e}, {place}, {version}...) is free text and stays as it is.
const TURNED: &[&str] = &["why", "what", "step", "on", "title", "message", "list", "types", "day", "size", "length", "for", "licence"];

/// The count in {n}: a whole number picks its plural form; a decimal ("1.5") takes Russian's few form
/// ("1,5 строки") and the other form elsewhere.
#[derive(Clone, Copy)]
enum Count {
    Whole(i64),
    Fraction,
}

/// The form of a msg entry for a count (None: not a plural, use `one`).
fn pick(f: &Forms, l: Lang, n: Option<Count>) -> Option<&'static str> {
    let n = match n {
        None => return f.one.or(f.other),
        Some(Count::Fraction) => return if l == Lang::Ru { f.few.or(f.other) } else { f.other.or(f.one) },
        Some(Count::Whole(n)) => n,
    };
    match plural_form(l, n) {
        Plural::One => f.one.or(f.other),
        Plural::Few => f.few.or(f.other).or(f.many),
        Plural::Many => f.many.or(f.other).or(f.few),
        Plural::Other => f.other.or(f.many).or(f.one),
    }
}

/// `parent`: the placeholder this text fills (None: a whole sentence).
fn turn(l: Lang, s: &str, depth: u32, parent: Option<&str>) -> Option<String> {
    if depth > 4 || s.is_empty() {
        return None;
    }
    let idx = index();
    let c = catalog();
    // a one-word filler ("Sound", "cancelled") inside a reason is more likely a name or an OS word than our text;
    // only steps, titles and the like take one-word turns
    let one_word_ok = depth == 0 || !s.trim().contains(' ') && matches!(parent, Some("step" | "on" | "title" | "for" | "licence" | "what"));
    let one_word = !s.trim().contains(' ');
    if let Some(&i) = idx.exact.get(s).filter(|_| !one_word || one_word_ok) {
        return pick(c.entries[i].get(l), l, None).map(|t| t.to_string());
    }
    for p in &idx.patterns {
        // a msgpart pattern ("{list} and {last}") only fills a list of file types inside a bigger sentence
        if c.entries[p.entry].kind == "msgpart" && !matches!(parent, Some("types" | "list")) {
            continue;
        }
        if let Some(caps) = match_pattern(p, s) {
            let n = p.names.iter().zip(&caps).find(|(n, _)| **n == "n").and_then(|(_, v)| english_number(v)).map(|(x, d)| match d {
                Some(_) => Count::Fraction,
                None => Count::Whole(x as i64),
            });
            let Some(text) = pick(c.entries[p.entry].get(l), l, n) else { continue };
            let turned: Vec<(&str, String)> = p.names.iter().zip(caps).map(|(n, v)| (*n, value(l, n, v, depth))).collect();
            let args: Vec<(&str, &str)> = turned.iter().map(|(n, v)| (*n, v.as_str())).collect();
            return Some(fill(text, &args).into_owned());
        }
    }
    if depth > 0 {
        if let Some(v) = size_words(l, s).or_else(|| day_words(l, s)) {
            return Some(v);
        }
        if let Some(v) = loose(l, s, depth).filter(|_| !one_word || one_word_ok) {
            return Some(v);
        }
    }
    // "What went wrong: why" when the first half is known (an unknown sentence is never half turned)
    if let Some((a, b)) = s.split_once(": ") {
        if let Some(ta) = turn(l, a, depth + 1, Some("what")) {
            let tb = turn(l, b, depth + 1, Some("why")).unwrap_or_else(|| b.to_string());
            return Some(format!("{ta}: {tb}"));
        }
    }
    None
}

/// A reason as a sentence-maker passes it on: its first letter lowered and its full stop taken off ("Couldn't make
/// captions: there is no sound in this file (or Windows can't decode it)"). Found again the same way.
fn loose(l: Lang, s: &str, depth: u32) -> Option<String> {
    let mut c = s.chars();
    let first = c.next()?;
    let upper = first.is_lowercase().then(|| first.to_uppercase().collect::<String>() + c.as_str());
    let base = upper.as_deref().unwrap_or(s);
    let try_one = |t: &str| -> Option<String> {
        let idx = index();
        let cat = catalog();
        idx.exact.get(t).and_then(|&i| pick(cat.entries[i].get(l), l, None)).map(str::to_string)
    };
    let (found, dotted) = match try_one(base) {
        Some(v) => (v, false),
        None => (try_one(&format!("{base}."))?, true),
    };
    let _ = depth;
    let out = if dotted { found.trim_end_matches('.').to_string() } else { found };
    Some(if upper.is_some() { crate::lower_first(&out) } else { out })
}

/// A filled-in part, turned.
fn value(l: Lang, name: &str, v: &str, depth: u32) -> String {
    if name == "n" || name.starts_with("num") {
        if let Some(x) = english_number(v) {
            return x.1.map(|d| fmt::dec_in(l, x.0, d)).unwrap_or_else(|| fmt::int_in(l, x.0 as i64));
        }
    }
    if !TURNED.contains(&name) {
        return v.to_string();
    }
    turn(l, v, depth + 1, Some(name)).unwrap_or_else(|| v.to_string())
}

/// An English number: digits with "," every three and an optional "." part. (value, decimals)
fn english_number(v: &str) -> Option<(f64, Option<usize>)> {
    let (neg, body) = match v.strip_prefix('-') {
        Some(b) => (true, b),
        None => (false, v),
    };
    let (whole, frac) = match body.split_once('.') {
        Some((w, f)) => (w, Some(f)),
        None => (body, None),
    };
    if whole.is_empty() || frac.is_some_and(|f| f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit())) {
        return None;
    }
    let groups: Vec<&str> = whole.split(',').collect();
    let ok = groups.iter().all(|g| !g.is_empty() && g.bytes().all(|b| b.is_ascii_digit()))
        && (groups.len() == 1 || (groups[0].len() <= 3 && groups[1..].iter().all(|g| g.len() == 3)));
    if !ok {
        return None;
    }
    let digits: String = groups.concat();
    let mut x: f64 = format!("{digits}.{}", frac.unwrap_or("0")).parse().ok()?;
    if neg {
        x = -x;
    }
    Some((x, frac.map(str::len)))
}

/// "3 MB", "1.5 MB", "850 KB", "2.1 GB", "512 bytes" in the language's way.
fn size_words(l: Lang, s: &str) -> Option<String> {
    let (num, unit) = s.split_once(' ')?;
    let (x, d) = english_number(num)?;
    let num = d.map(|d| fmt::dec_in(l, x, d)).unwrap_or_else(|| fmt::int_in(l, x as i64));
    let key = match unit {
        "KB" => "unit.kb",
        "MB" => "unit.mb",
        "GB" => "unit.gb",
        "s" => "unit.s",
        "bytes" | "byte" => return Some(crate::tn_in(l, "unit.bytes", x as i64, &[])),
        _ => return None,
    };
    Some(fmt::unit(l, key, &num))
}

/// The system crate's "30 Nov at 14:05" (report.rs day_words) as fmt::day_time writes it.
fn day_words(l: Lang, s: &str) -> Option<String> {
    const MON: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mut it = s.splitn(4, ' ');
    let (d, mon, at, hm) = (it.next()?, it.next()?, it.next()?, it.next()?);
    let d: u8 = d.parse().ok().filter(|d| (1..=31).contains(d))?;
    let m = MON.iter().position(|x| *x == mon)? as u8 + 1;
    let (h, mi) = hm.split_once(':')?;
    let (h, mi): (u8, u8) = (h.parse().ok()?, mi.parse().ok()?);
    if at != "at" || h > 23 || mi > 59 {
        return None;
    }
    Some(fmt::day_time_in(l, fmt::Civil::new(2000, m, d, h, mi)))
}

/// The placeholders' values if `s` has this pattern's shape (each placeholder takes at least one character; the
/// first way that fits, trying shorter values first).
fn match_pattern<'a>(p: &Pattern, s: &'a str) -> Option<Vec<&'a str>> {
    let first = p.lits[0];
    let rest = s.strip_prefix(first)?;
    let mut caps = Vec::with_capacity(p.names.len());
    if fit(&p.lits[1..], rest, &mut caps) { Some(caps) } else { None }
}

fn fit<'a>(lits: &[&str], s: &'a str, caps: &mut Vec<&'a str>) -> bool {
    // lits[0] follows the next placeholder
    let Some((&lit, more)) = lits.split_first() else { return s.is_empty() };
    if more.is_empty() {
        // the last placeholder takes everything up to the closing literal
        if s.len() > lit.len() && s.ends_with(lit) {
            caps.push(&s[..s.len() - lit.len()]);
            return true;
        }
        return false;
    }
    let mut from = 1;
    while from <= s.len() {
        while from < s.len() && !s.is_char_boundary(from) {
            from += 1;
        }
        let Some(off) = s.get(from..).and_then(|t| t.find(lit)) else { return false };
        let at = from + off;
        caps.push(&s[..at]);
        if fit(more, &s[at + lit.len()..], caps) {
            return true;
        }
        caps.pop();
        from = at + 1;
    }
    false
}
