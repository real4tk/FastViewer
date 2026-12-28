//! The saved words (FastViewer 1.34's %APPDATA%\FastViewer\words.jsonl, one JSON object a line). Only ever read here.
use crate::json;
use std::path::Path;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SavedWord {
    /// The form in the line, with its stress mark when known ("смотре́л").
    pub word: String,
    /// The base form without ("смотреть") and with stress ("смотре́ть").
    pub lemma: String,
    pub shown: String,
    pub lang: String,
    /// "verb, imperfective" (fvdict's words, always English).
    pub kind: String,
    pub meaning: String,
    pub meaning_lang: String,
    pub line: String,
    pub line_tr: String,
    pub file: String,
    /// The start of the subtitle line in the video, seconds.
    pub at: f64,
    /// "2026-12-20 22:51:07" (sorts as text).
    pub added: String,
    pub forms: Vec<String>,
}

/// The look-up key of a word, as 1.34 and fvdict make it: lower case, no stress marks, ё as е, ’ as '.
pub fn key(w: &str) -> String {
    plain(w).to_lowercase().chars().map(|c| match c {
        'ё' => 'е',
        '’' => '\'',
        c => c,
    }).collect()
}

/// A word without its stress marks (a combining е + diaeresis becomes ё again, и + breve й).
pub fn plain(w: &str) -> String {
    let mut o = String::with_capacity(w.len());
    for c in w.chars() {
        match (c, o.chars().last()) {
            ('\u{301}' | '\u{300}', _) => {}
            ('\u{308}', Some(l @ ('е' | 'Е'))) => {
                o.pop();
                o.push(if l == 'е' { 'ё' } else { 'Ё' });
            }
            ('\u{306}', Some(l @ ('и' | 'И'))) => {
                o.pop();
                o.push(if l == 'и' { 'й' } else { 'Й' });
            }
            _ => o.push(c),
        }
    }
    o
}

impl SavedWord {
    /// What progress is kept under: language and base form (a word saved again in another scene carries on).
    pub fn id(&self) -> String {
        format!("{}:{}", self.lang, key(&self.lemma))
    }

    pub fn from_line(l: &str) -> Option<SavedWord> {
        let j = json::parse(l.trim_start_matches('\u{feff}').trim())?;
        let t = |k: &str| j.text(k).unwrap_or_default();
        let w = SavedWord {
            word: t("word"),
            lemma: t("lemma"),
            shown: t("shown"),
            lang: j.text("lang").unwrap_or_else(|| "ru".into()),
            kind: t("kind"),
            meaning: t("meaning"),
            meaning_lang: t("meaningLang"),
            line: t("line"),
            line_tr: t("lineTr"),
            file: t("file"),
            at: j.num("at").unwrap_or(0.0).max(0.0),
            added: t("added"),
            forms: j.texts("forms"),
        };
        (!key(&w.lemma).is_empty()).then_some(w)
    }
}

/// The words in `lang` ("ru"), oldest first. A broken line is skipped; a word that is in the list twice counts once
/// (its newest scene). No file = no words.
pub fn read(path: &Path, lang: &str) -> std::io::Result<Vec<SavedWord>> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    Ok(from_text(&String::from_utf8_lossy(&bytes), lang))
}

pub fn from_text(text: &str, lang: &str) -> Vec<SavedWord> {
    let mut out: Vec<SavedWord> = Vec::new();
    for w in text.lines().filter_map(SavedWord::from_line).filter(|w| w.lang == lang) {
        out.retain(|o| o.id() != w.id());
        out.push(w);
    }
    out.sort_by(|a, b| a.added.cmp(&b.added));
    out
}
