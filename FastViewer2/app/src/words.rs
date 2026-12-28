// My words (1.34's Words.cs): the words saved from the word card, each with its base form, meaning, the line it was in
// (and that line translated), the video and the moment. Kept in 1.x's own %APPDATA%\FastViewer\words.jsonl, one word a
// line, in place and in 1.34's format: 1.34 and 2.0 share the list, whichever is open. One list for every window of
// this process; a change made by another process is taken in when a window is activated or the list is used.
// Tests: `--words <file>` (else next to the scratch settings.ini, never the user's own).
use crate::json::{J, obj};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::SystemTime;

// ---------------------------------------------------------------- words in a text

fn letter(c: char) -> bool {
    // letters and combining marks (1.34's [\p{L}\p{M}])
    c.is_alphabetic() || matches!(c as u32, 0x300..=0x36F | 0x483..=0x489 | 0x1AB0..=0x1AFF | 0x1DC0..=0x1DFF | 0x20D0..=0x20FF | 0xFE20..=0xFE2F)
}

/// One word of a text: where it starts and how long it is (UTF-16 units, as DirectWrite counts), and itself.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found<'a> {
    pub start: u32,
    pub len: u32,
    pub word: &'a str,
}

/// The words of a text: runs of letters, with - ' ’ allowed between letters.
pub fn words(text: &str) -> Vec<Found<'_>> {
    let mut out = Vec::new();
    let mut open: Option<(usize, u32)> = None; // byte and UTF-16 start
    let (mut end, mut end16) = (0usize, 0u32); // just past the last letter
    let mut joint = false; // a - ' ’ right after a letter: part of the word only when a letter follows
    let mut at16 = 0u32;
    for (i, c) in text.char_indices() {
        if letter(c) {
            if open.is_none() {
                open = Some((i, at16));
            }
            joint = false;
            (end, end16) = (i + c.len_utf8(), at16 + c.len_utf16() as u32);
        } else if open.is_some() && !joint && matches!(c, '-' | '\'' | '\u{2019}') {
            joint = true;
        } else if let Some((s, s16)) = open.take() {
            out.push(Found { start: s16, len: end16 - s16, word: &text[s..end] });
            joint = false;
        }
        at16 += c.len_utf16() as u32;
    }
    if let Some((s, s16)) = open {
        out.push(Found { start: s16, len: end16 - s16, word: &text[s..end] });
    }
    out
}

pub fn is_cyrillic(s: &str) -> bool {
    s.chars().any(|c| ('\u{0400}'..='\u{04FF}').contains(&c))
}

fn normalize(s: &str, form: windows::Win32::Globalization::NORM_FORM) -> String {
    use windows::Win32::Globalization::NormalizeString;
    let src: Vec<u16> = s.encode_utf16().collect();
    if src.is_empty() {
        return String::new();
    }
    // (twice the room and some is plenty for a word; a refusal leaves the text as it was)
    let mut buf = vec![0u16; src.len() * 4 + 16];
    let n = unsafe { NormalizeString(form, &src, Some(&mut buf)) };
    if n <= 0 { s.to_string() } else { String::from_utf16_lossy(&buf[..n as usize]) }
}

/// The form a word is kept and compared in: small letters, no stress marks, ё as е (as fvdict and 1.34 do).
pub fn key(word: &str) -> String {
    use windows::Win32::Globalization::{NormalizationC, NormalizationD};
    let plain = word.chars().all(|c| c.is_ascii() || ('\u{0410}'..='\u{044F}').contains(&c) || matches!(c, 'ё' | 'Ё' | '\u{2019}' | '\u{0301}' | '\u{0300}'));
    let clean = |s: &str| -> String { s.chars().filter(|c| !matches!(c, '\u{0301}' | '\u{0300}')).map(|c| if c == '\u{2019}' { '\'' } else { c }).collect() };
    // (nearly every word: nothing for Windows to take apart)
    let s = if plain { clean(word) } else { normalize(&clean(&normalize(word, NormalizationD)), NormalizationC) };
    s.to_lowercase().replace('ё', "е")
}

// ---------------------------------------------------------------- a saved word

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Word {
    pub word: Option<String>,
    pub lemma: String,
    pub shown: Option<String>,
    pub lang: String,
    pub kind: Option<String>,
    pub meaning: Option<String>,
    pub meaning_lang: Option<String>,
    pub line: Option<String>,
    pub line_tr: Option<String>,
    pub file: Option<String>,
    pub at: f64,
    /// "yyyy-MM-dd HH:mm:ss" (sorts as text).
    pub added: String,
    pub forms: Vec<String>,
}

impl Word {
    pub fn name(&self) -> &str {
        self.shown.as_deref().unwrap_or(&self.lemma)
    }
    pub fn is(&self, lemma_key: &str, lang: &str) -> bool {
        self.lang == lang && key(&self.lemma) == lemma_key
    }
    /// Every spelling that is this word.
    pub fn keys(&self) -> HashSet<String> {
        let mut k: HashSet<String> = self.forms.iter().map(|f| key(f)).collect();
        k.insert(key(&self.lemma));
        if let Some(w) = &self.word {
            k.insert(key(w));
        }
        k
    }
    /// 1.34's line, its fields in its order.
    pub fn to_json(&self) -> J {
        obj(vec![
            ("word", self.word.clone().into()),
            ("lemma", self.lemma.clone().into()),
            ("shown", self.shown.clone().into()),
            ("lang", self.lang.clone().into()),
            ("kind", self.kind.clone().into()),
            ("meaning", self.meaning.clone().into()),
            ("meaningLang", self.meaning_lang.clone().into()),
            ("line", self.line.clone().into()),
            ("lineTr", self.line_tr.clone().into()),
            ("file", self.file.clone().into()),
            ("at", J::Num((self.at * 1000.0).round() / 1000.0)),
            ("added", self.added.clone().into()),
            ("forms", J::Arr(self.forms.iter().map(|f| f.as_str().into()).collect())),
        ])
    }
    pub fn from_json(j: &J) -> Option<Word> {
        let lemma = j.text("lemma")?;
        let added = j.str("added").filter(|a| a.len() == 19 && a.is_ascii()).unwrap_or_else(|| "0001-01-01 00:00:00".into());
        Some(Word {
            word: j.str("word"),
            lemma,
            shown: j.str("shown"),
            lang: j.str("lang").unwrap_or_else(|| "ru".into()),
            kind: j.str("kind"),
            meaning: j.str("meaning"),
            meaning_lang: j.str("meaningLang"),
            line: j.str("line"),
            line_tr: j.str("lineTr"),
            file: j.str("file"),
            at: j.num("at").unwrap_or(0.0),
            added,
            forms: j.strings("forms"),
        })
    }
}

// ---------------------------------------------------------------- the list

#[derive(Default)]
struct Book {
    words: Vec<Word>,
    /// Lines that couldn't be read: kept as they are (1.34 drops them when it saves).
    strange: Vec<String>,
    time: Option<SystemTime>,
}

/// The list as it is worked on: held while the file is read or written (on a thread).
static BOOK: Mutex<Option<Book>> = Mutex::new(None);
/// The list as last read or written, for the window and the subtitles: held only to swap it, never during file work.
#[derive(Default)]
struct Now {
    words: Vec<Word>,
    keys: Arc<HashSet<String>>,
}
static NOW: Mutex<Option<Arc<Now>>> = Mutex::new(None);
fn now() -> Option<Arc<Now>> {
    NOW.lock().unwrap_or_else(|e| e.into_inner()).clone()
}
/// Goes up with every change; 0 = not read yet. (Looked at every frame: no lock.)
static VERSION: AtomicU64 = AtomicU64::new(0);

pub fn version() -> u64 {
    VERSION.load(Ordering::Acquire)
}

pub fn path() -> PathBuf {
    match crate::util::arg("--words") {
        Some(f) => PathBuf::from(f),
        None => crate::settings::path().with_file_name("words.jsonl"),
    }
}

fn lock() -> MutexGuard<'static, Option<Book>> {
    BOOK.lock().unwrap_or_else(|e| e.into_inner())
}

fn time_of(p: &PathBuf) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

fn parse(text: &str) -> (Vec<Word>, Vec<String>) {
    let (mut list, mut strange) = (Vec::new(), Vec::new());
    for l in text.trim_start_matches('\u{FEFF}').lines() {
        if l.trim().is_empty() {
            continue;
        }
        match J::parse(l).as_ref().and_then(Word::from_json) {
            Some(w) => list.push(w),
            None => strange.push(l.to_string()),
        }
    }
    (list, strange)
}

impl Book {
    fn set(&mut self, list: Vec<Word>) {
        let mut keys = HashSet::new();
        for w in &list {
            keys.insert(key(&w.lemma));
            keys.extend(w.forms.iter().map(|f| key(f)));
        }
        self.words = list.clone();
        *NOW.lock().unwrap_or_else(|e| e.into_inner()) = Some(Arc::new(Now { words: list, keys: Arc::new(keys) }));
        VERSION.fetch_add(1, Ordering::AcqRel);
    }

    fn write(&mut self, list: Vec<Word>) -> Result<(), String> {
        let p = path();
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        let mut s = String::new();
        for w in &list {
            s.push_str(&w.to_json().write());
            s.push_str("\r\n");
        }
        for l in &self.strange {
            s.push_str(l);
            s.push_str("\r\n");
        }
        let tmp = PathBuf::from(format!("{}.tmp", p.display()));
        // (on the disk before it takes the list's place: a power cut leaves the old list or the new one)
        std::fs::File::create(&tmp).and_then(|mut f| std::io::Write::write_all(&mut f, s.as_bytes()).and_then(|_| f.sync_all())).map_err(|e| e.to_string())?;
        // (1.34 or a backup program may hold the file for a moment)
        let mut r = Ok(());
        for i in 0..6 {
            r = std::fs::rename(&tmp, &p);
            if r.is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15 * (i + 1)));
        }
        if let Err(e) = r {
            let _ = std::fs::remove_file(&tmp);
            return Err(e.to_string());
        }
        self.time = time_of(&p);
        self.set(list);
        Ok(())
    }
}

/// The list as the file has it now (read again only when the file changed). An unreadable file is an error, so a save
/// never writes a new list over one that couldn't be read.
fn fresh(g: &mut Option<Book>) -> Result<&mut Book, String> {
    let p = path();
    let time = time_of(&p);
    let same = g.as_ref().is_some_and(|b| b.time == time);
    if !same {
        let mut r = Ok(String::new());
        if time.is_some() {
            for i in 0..6 {
                r = std::fs::read(&p).map(|b| String::from_utf8_lossy(&b).into_owned());
                match &r {
                    Err(e) if e.kind() != std::io::ErrorKind::NotFound => std::thread::sleep(std::time::Duration::from_millis(15 * (i + 1))),
                    _ => break,
                }
            }
        }
        let text = match r {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => return Err(e.to_string()),
        };
        let (list, strange) = parse(&text);
        let b = g.get_or_insert_with(Book::default);
        b.strange = strange;
        b.time = time;
        b.set(list);
    }
    Ok(g.as_mut().unwrap())
}

/// Reads the list if it wasn't yet, or changed on disk since.
pub fn load() {
    let mut g = lock();
    if let Err(e) = fresh(&mut g) {
        crate::util::log(&format!("words: the list couldn't be read: {e}"));
    }
}

/// A window became active: the list again, if it was read before and another program changed it.
pub fn sync() {
    if version() > 0 {
        load();
    }
}

pub fn list() -> Vec<Word> {
    now().map(|b| b.words.clone()).unwrap_or_default()
}

pub fn count() -> usize {
    now().map(|b| b.words.len()).unwrap_or(0)
}

/// Every form of every saved word (`key`), for the underline.
pub fn keys() -> Arc<HashSet<String>> {
    now().map(|b| b.keys.clone()).unwrap_or_default()
}

pub fn is_saved(lemma: &str, lang: &str) -> bool {
    let k = key(lemma);
    now().is_some_and(|b| b.words.iter().any(|w| w.is(&k, lang)))
}

/// Saves a word; one that is in the list already (saved in another window, or in 1.34) stays as it is.
pub fn add(w: Word) -> Result<(), String> {
    let mut g = lock();
    let b = fresh(&mut g)?;
    let k = key(&w.lemma);
    if b.words.iter().any(|x| x.is(&k, &w.lang)) {
        return Ok(());
    }
    let mut list = b.words.clone();
    list.push(w);
    b.write(list)
}

/// Takes a word out; gives what went (for Undo).
pub fn remove(lemma: &str, lang: &str) -> Result<Vec<Word>, String> {
    let k = key(lemma);
    let mut g = lock();
    let b = fresh(&mut g)?;
    let (gone, stay): (Vec<Word>, Vec<Word>) = b.words.iter().cloned().partition(|w| w.is(&k, lang));
    if !gone.is_empty() {
        b.write(stay)?;
    }
    Ok(gone)
}

/// Undo: the words taken out are back where they were (by the time they were saved).
pub fn put_back(gone: &[Word]) -> Result<(), String> {
    let mut g = lock();
    let b = fresh(&mut g)?;
    let mut list = b.words.clone();
    for w in gone {
        if !list.iter().any(|x| x.lang == w.lang && x.lemma == w.lemma) {
            list.push(w.clone());
        }
    }
    list.sort_by(|a, b| a.added.cmp(&b.added));
    b.write(list)
}

/// A saved word's other forms, from the dictionary.
pub fn set_forms(lemma: &str, lang: &str, forms: Vec<String>) -> Result<(), String> {
    let mut g = lock();
    let b = fresh(&mut g)?;
    let mut list = b.words.clone();
    let Some(w) = list.iter_mut().find(|w| w.lang == lang && w.lemma == lemma) else { return Ok(()) };
    w.forms = forms;
    b.write(list)
}

// ---------------------------------------------------------------- Anki

fn html(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            c => o.push(c),
        }
    }
    o
}

fn cell(s: &str) -> String {
    s.replace('\t', " ").replace('\r', "").replace('\n', "<br>")
}

/// (text, is this word) pieces of a saved word's line, the line breaks as spaces.
pub fn line_pieces(w: &Word) -> Vec<(String, bool)> {
    let flat = w.line.as_deref().unwrap_or("").replace('\n', " ");
    let keys = w.keys();
    let mut out: Vec<(String, bool)> = Vec::new();
    let mut at = 0usize;
    for f in words(&flat) {
        if !keys.contains(&key(f.word)) {
            continue;
        }
        let s = f.word.as_ptr() as usize - flat.as_ptr() as usize;
        if s > at {
            out.push((flat[at..s].to_string(), false));
        }
        out.push((f.word.to_string(), true));
        at = s + f.word.len();
    }
    if at < flat.len() {
        out.push((flat[at..].to_string(), false));
    }
    out
}

/// "Episode 5 12:34": the video's name without its extension.
pub fn video_name(w: &Word) -> String {
    w.file.as_deref().and_then(|f| std::path::Path::new(f).file_stem()).map(|s| s.to_string_lossy().into_owned()).unwrap_or_default()
}

/// Tab-separated, with the header lines Anki 2.1.54+ reads (columns, HTML on, a tag): File > Import takes it as it is.
pub fn anki_text(list: &[Word], clock: &dyn Fn(f64) -> String) -> String {
    let mut s = String::from("#separator:tab\n#html:true\n#columns:Word\tMeaning\tSentence\tTranslation\tSource\n#tags column:6\n");
    for w in list {
        let kind = w.kind.as_deref().filter(|k| !k.is_empty()).map(|k| format!("<br><small>{}</small>", html(k))).unwrap_or_default();
        let sentence: String = line_pieces(w).iter().map(|(t, hit)| if *hit { format!("<b>{}</b>", html(t)) } else { html(t) }).collect();
        let cells = [
            html(w.name()),
            html(w.meaning.as_deref().unwrap_or("")) + &kind,
            sentence,
            html(&w.line_tr.as_deref().unwrap_or("").replace('\n', " ")),
            html(&format!("{} {}", video_name(w), clock(w.at))),
        ];
        for c in &cells {
            s.push_str(&cell(c));
            s.push('\t');
        }
        s.push_str("FastViewer\n");
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(t: &str) -> Vec<&str> {
        words(t).iter().map(|f| f.word).collect()
    }

    #[test]
    fn finds_words() {
        assert_eq!(all("- Кто-то, don't stop! rock-'n 'tis x- 5pm"), ["Кто-то", "don't", "stop", "rock", "n", "tis", "x", "pm"]);
        assert_eq!(all("смотре\u{301}ть it\u{2019}s"), ["смотре\u{301}ть", "it\u{2019}s"]);
        assert_eq!(all(" ... 12"), Vec::<&str>::new());
        let f = words("\u{1F600} я иду");
        assert_eq!((f[1].start, f[1].len), (5, 3)); // UTF-16: the emoji is two
    }

    #[test]
    fn keys_like_134() {
        assert_eq!(key("Смотре\u{301}ть"), "смотреть");
        assert_eq!(key("Ёлка"), "елка");
        assert_eq!(key("Чай"), "чай");
        assert_eq!(key("Чаи\u{306}"), "чай");
        assert_eq!(key("CAFÉ"), "cafe");
        assert_eq!(key("Don\u{2019}t"), "don't");
        assert_eq!(key("naïve"), "naïve");
    }

    #[test]
    fn a_line_of_134_and_back() {
        let l = r#"{"word":"смотрел","lemma":"смотреть","shown":"смотре\u0301ть","lang":"ru","kind":"verb, imperfective","meaning":"to watch; to look","meaningLang":"en","line":"Я \u003ci\u003eсмотрел\nкино","lineTr":null,"file":"C:\\a\\b.mp4","at":12.34,"added":"2026-12-20 10:11:12","forms":["смотрю","смотрел"]}"#;
        let (list, strange) = parse(&format!("\u{FEFF}{l}\n\nbroken\n{{\"word\":\"x\"}}\n"));
        assert_eq!((list.len(), strange.len()), (1, 2));
        let w = &list[0];
        assert_eq!(w.line.as_deref(), Some("Я <i>смотрел\nкино"));
        assert_eq!(w.line_tr, None);
        assert_eq!(Word::from_json(&J::parse(&w.to_json().write()).unwrap()).unwrap(), *w);
        assert!(w.to_json().write().starts_with("{\"word\":\"смотрел\",\"lemma\":\"смотреть\",\"shown\":"));
        let a = anki_text(&list, &|t| format!("0:{:02}", t as u32));
        assert!(a.ends_with("смотре\u{301}ть\tto watch; to look<br><small>verb, imperfective</small>\tЯ &lt;i&gt;<b>смотрел</b> кино\t\tb 0:12\tFastViewer\n"), "{a}");
    }
}
