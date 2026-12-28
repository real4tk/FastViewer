// The catalog: every text FastViewer 2.0 shows, in American English, Dutch and Russian, read from the text files in
// `catalog\` (built into the exe with include_str!, parsed once on first use: ~1 ms).
//
// File format (see catalog\README.txt):
//   ## Section                         a heading for the review lists
//   key kind place...                  an entry: a stable key, how it is shown (for the measuring), where it lives
//     en Text                          one form per language ...
//     en.one {n} file                  ... or plural forms: en/nl one + other, ru one + few + many
//     note Anything for the reviewer or the connecting chat
// Text is everything after the language code and one space (leading spaces are kept); there are no line breaks.
// Placeholders are {name}.
use std::collections::HashMap;
use std::sync::OnceLock;

use crate::Lang;

pub(crate) const FILES: &[(&str, &str)] = &[
    ("app_viewer.txt", include_str!("../catalog/app_viewer.txt")),
    ("app_menus.txt", include_str!("../catalog/app_menus.txt")),
    ("app_settings.txt", include_str!("../catalog/app_settings.txt")),
    ("app_custom.txt", include_str!("../catalog/app_custom.txt")),
    ("app_bars.txt", include_str!("../catalog/app_bars.txt")),
    ("app_video.txt", include_str!("../catalog/app_video.txt")),
    ("app_editor.txt", include_str!("../catalog/app_editor.txt")),
    ("app_grid.txt", include_str!("../catalog/app_grid.txt")),
    ("app_names.txt", include_str!("../catalog/app_names.txt")),
    ("keys.txt", include_str!("../catalog/keys.txt")),
    ("system.txt", include_str!("../catalog/system.txt")),
    ("captions.txt", include_str!("../catalog/captions.txt")),
    ("engine.txt", include_str!("../catalog/engine.txt")),
    ("language.txt", include_str!("../catalog/language.txt")),
    ("health.txt", include_str!("../catalog/health.txt")),
    ("app_4d.txt", include_str!("../catalog/app_4d.txt")),
    ("app_practice.txt", include_str!("../catalog/app_practice.txt")),
    ("words.txt", include_str!("../catalog/words.txt")),
    ("beta7.txt", include_str!("../catalog/beta7.txt")),
];

/// The forms of one text in one language.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Forms {
    /// The text (or the "one" form of a plural).
    pub one: Option<&'static str>,
    pub few: Option<&'static str>,
    pub many: Option<&'static str>,
    pub other: Option<&'static str>,
}

impl Forms {
    pub fn is_plural(&self) -> bool {
        self.few.is_some() || self.many.is_some() || self.other.is_some()
    }
    pub fn is_empty(&self) -> bool {
        self.one.is_none() && !self.is_plural()
    }
    /// Every form there is (for checks and the measuring).
    pub fn all(&self) -> Vec<&'static str> {
        [self.one, self.few, self.many, self.other].into_iter().flatten().collect()
    }
}

#[derive(Clone, Debug)]
pub struct Entry {
    pub key: &'static str,
    /// How it is shown: menu, dd, seg=<group>, btn, rail, label, tip, toast, card, dialog, name ... (catalog\README.txt)
    pub kind: &'static str,
    pub place: &'static str,
    pub section: &'static str,
    pub file: &'static str,
    pub line: usize,
    pub forms: [Forms; 3],
    pub note: Option<&'static str>,
}

impl Entry {
    pub fn get(&self, l: Lang) -> &Forms {
        &self.forms[l as usize]
    }
}

pub struct Catalog {
    pub entries: Vec<Entry>,
    pub by_key: HashMap<&'static str, usize>,
    /// Problems found while reading (a wrong line, a key twice): the checks list them; lookups still work.
    pub problems: Vec<String>,
}

pub fn catalog() -> &'static Catalog {
    static C: OnceLock<Catalog> = OnceLock::new();
    C.get_or_init(|| parse(FILES))
}

pub(crate) fn parse(files: &[(&'static str, &'static str)]) -> Catalog {
    let mut entries: Vec<Entry> = Vec::new();
    let mut by_key = HashMap::new();
    let mut problems = Vec::new();
    for &(file, text) in files {
        let mut section = "";
        for (i, raw) in text.lines().enumerate() {
            let line_no = i + 1;
            let line = raw.trim_end_matches('\r');
            if line.trim().is_empty() || line.starts_with("# ") || line == "#" {
                continue;
            }
            if let Some(s) = line.strip_prefix("## ") {
                section = s.trim();
                continue;
            }
            if !line.starts_with(' ') {
                // an entry's first line: key kind place...
                let mut parts = line.splitn(3, ' ');
                let key = parts.next().unwrap_or("");
                let kind = parts.next().unwrap_or("");
                let place = parts.next().unwrap_or("").trim();
                if key.is_empty() || kind.is_empty() {
                    problems.push(format!("{file}:{line_no}: an entry needs a key and a kind: {line}"));
                }
                if by_key.insert(key, entries.len()).is_some() {
                    problems.push(format!("{file}:{line_no}: the key {key} is there twice"));
                }
                entries.push(Entry { key, kind, place, section, file, line: line_no, forms: Default::default(), note: None });
                continue;
            }
            let body = line.trim_start();
            let Some(e) = entries.last_mut() else {
                problems.push(format!("{file}:{line_no}: text before the first entry"));
                continue;
            };
            let (tag, value) = match body.find(' ') {
                Some(p) => (&body[..p], &body[p + 1..]),
                None => (body, ""),
            };
            if tag == "note" {
                e.note = Some(value);
                continue;
            }
            let (lang, form) = match tag.split_once('.') {
                Some((l, f)) => (l, f),
                None => (tag, "one"),
            };
            let Some(l) = Lang::from_code(lang) else {
                problems.push(format!("{file}:{line_no}: unknown language or tag {tag:?} in {}", e.key));
                continue;
            };
            let f = &mut e.forms[l as usize];
            let slot = match form {
                "one" => &mut f.one,
                "few" => &mut f.few,
                "many" => &mut f.many,
                "other" => &mut f.other,
                _ => {
                    problems.push(format!("{file}:{line_no}: unknown plural form {form:?} in {}", e.key));
                    continue;
                }
            };
            if slot.is_some() {
                problems.push(format!("{file}:{line_no}: {} has {tag} twice", e.key));
            }
            *slot = Some(value);
        }
    }
    Catalog { entries, by_key, problems }
}
