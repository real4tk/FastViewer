// Text: DirectWrite layouts are made once per (text, style, width) and reused until unused for a while. Drawing a
// frame never lays out text again unless the text or its width changed.
use crate::gfx::TextRef;
use crate::util::{SendPtr, wide};
use std::collections::HashMap;
use windows::{
    Win32::Graphics::DirectWrite::*,
    core::*,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Font {
    Ui,
    Icons,
    /// Inter (embedded, Regular 400 + SemiBold 600): Halo and Ink.
    Inter,
    /// One of Windows' own fonts by name (`FONT_NAMES`), for looks and Custom looks.
    Named(u8),
}

/// Fonts a look or a Custom look can use besides Inter and the UI font (1.x's Custom look list).
pub const FONT_NAMES: [&str; 9] = ["Segoe UI", "Segoe UI Variable Text", "Bahnschrift", "Calibri", "Verdana", "Georgia", "Trebuchet MS", "Consolas", "Comic Sans MS"];

impl Font {
    /// A font by its name ("Inter", "Segoe UI", ...): None if it isn't one we offer.
    pub fn by_name(n: &str) -> Option<Font> {
        if n.eq_ignore_ascii_case("Inter") {
            return Some(Font::Inter);
        }
        FONT_NAMES.iter().position(|f| f.eq_ignore_ascii_case(n)).map(|i| Font::Named(i as u8))
    }
    pub fn name(self) -> &'static str {
        match self {
            Font::Inter => "Inter",
            Font::Named(i) => FONT_NAMES.get(i as usize).copied().unwrap_or("Segoe UI"),
            Font::Ui => "Segoe UI Variable Text",
            Font::Icons => "Segoe Fluent Icons",
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct TextStyle {
    pub font: Font,
    pub size: f32,
    pub weight: u16,
    /// 0 left, 1 centre, 2 right (inside the layout width)
    pub align: u8,
    pub wrap: bool,
    /// Cut with "..." when too wide (single line).
    pub ellipsis: bool,
    /// Even-width digits (OpenType `tnum`), so times and counters don't shift.
    pub tnum: bool,
    /// Extra space after every character, DIPs (negative = tighter, for big titles).
    pub spacing: f32,
}

impl TextStyle {
    pub const fn ui(size: f32, weight: u16) -> TextStyle {
        TextStyle { font: Font::Ui, size, weight, align: 0, wrap: false, ellipsis: true, tnum: false, spacing: 0.0 }
    }
    pub const fn icon(size: f32) -> TextStyle {
        TextStyle { font: Font::Icons, size, weight: 400, align: 0, wrap: false, ellipsis: false, tnum: false, spacing: 0.0 }
    }
    fn key(&self) -> Key {
        (self.font, self.size.to_bits(), self.weight, self.align, self.wrap, self.ellipsis, self.tnum, self.spacing.to_bits())
    }
}

type Key = (Font, u32, u16, u8, bool, bool, bool, u32);

/// A piece of a text with a look of its own (the word card, My words): semibold, in the second colour, another size
/// (0 = the text's own).
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Run {
    pub text: String,
    pub bold: bool,
    pub second: bool,
    pub size: f32,
}
impl Run {
    /// The text as it is laid out: without stress marks (paint.rs `rich_text` draws those itself: most fonts put
    /// U+0301 beside a Cyrillic letter, over the next one).
    pub fn drawn(&self) -> std::borrow::Cow<'_, str> {
        if self.text.contains('\u{301}') { self.text.replace('\u{301}', "").into() } else { self.text.as_str().into() }
    }
    pub fn new(text: impl Into<String>) -> Run {
        Run { text: text.into(), ..Default::default() }
    }
    pub fn bold(mut self) -> Run {
        self.bold = true;
        self
    }
    pub fn second(mut self) -> Run {
        self.second = true;
        self
    }
    pub fn size(mut self, s: f32) -> Run {
        self.size = s;
        self
    }
}

thread_local! {
    /// Tests (`Ui::lint`, the boundary sweep): while a lint pass records, the words of every layout handed out, by
    /// the layout's own address (paint.rs `text` only sees the layout).
    pub(crate) static LINT_TEXTS: std::cell::RefCell<Option<HashMap<usize, (String, bool)>>> = const { std::cell::RefCell::new(None) };
}
pub(crate) fn lint_key(l: &Laid) -> usize {
    windows::core::Interface::as_raw(&l.layout.0) as usize
}
fn lint_on() -> bool {
    LINT_TEXTS.with(|m| m.borrow().is_some())
}
fn lint_note(l: &Laid, text: &str, cut: bool) {
    LINT_TEXTS.with(|m| {
        if let Some(m) = m.borrow_mut().as_mut() {
            m.insert(lint_key(l), (text.to_string(), cut));
        }
    });
}

#[derive(Clone)]
pub struct Laid {
    pub layout: TextRef,
    /// Size of the ink box the layout takes (DIPs).
    pub w: f32,
    pub h: f32,
    pub baseline: f32,
    /// True if cut with "...".
    pub trimmed: bool,
    /// Icon-font layouts: the glyph and size, so Halo / Ink can draw the line icon instead (paint.rs `text`).
    pub glyph: Option<char>,
    pub size: f32,
}

struct Entry {
    laid: Laid,
    used: u64,
}

/// True if Windows has this font family (the Custom look's font list shows only these: 1.x "when installed").
pub fn installed(name: &str) -> bool {
    if name == "Inter" || name == "Default" {
        return true; // (Inter is built in)
    }
    unsafe {
        let Ok(dw) = DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED) else { return true };
        let mut coll = None;
        if dw.GetSystemFontCollection(&mut coll, false).is_err() {
            return true;
        }
        let Some(coll) = coll else { return true };
        let (mut idx, mut ex) = (0u32, BOOL(0));
        // (`--no-font <name>`: a test pretends a font is missing)
        if crate::util::arg("--no-font").map(|n| n.replace('_', " ") == name).unwrap_or(false) {
            return false;
        }
        coll.FindFamilyName(&HSTRING::from(name), &mut idx, &mut ex).is_ok() && ex.as_bool()
    }
}

pub struct TextSys {
    pub dw: IDWriteFactory,
    ui_family: String,
    icon_family: String,
    formats: HashMap<(Font, u32, u16, u8, bool, bool), IDWriteTextFormat>,
    /// The embedded Inter files as a font collection.
    inter: Option<IDWriteFontCollection1>,
    tnum: Option<IDWriteTypography>,
    /// text -> its layouts (by style and width); looked up by &str, no allocation
    cache: HashMap<String, Vec<(Key, u32, Entry)>>,
    count: usize,
    frame: u64,
    /// fvlang::generation() the formats and layouts were made in: a language switch makes them again (the locale
    /// decides line breaking and font fallback; the cache is keyed by the text only).
    lang_gen: u32,
    pub made: u64,
}

impl TextSys {
    pub fn new() -> Result<TextSys> {
        unsafe {
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut coll = None;
            dw.GetSystemFontCollection(&mut coll, false)?;
            let coll = coll.unwrap();
            let has = |name: &str| -> bool {
                let (mut idx, mut ex) = (0u32, BOOL(0));
                let n = HSTRING::from(name);
                coll.FindFamilyName(&n, &mut idx, &mut ex).is_ok() && ex.as_bool()
            };
            // Windows 11 has the Fluent icon font; Windows 10 has MDL2 with the same code points for what we use.
            let icon_family = if has("Segoe Fluent Icons") { "Segoe Fluent Icons" } else { "Segoe MDL2 Assets" }.to_string();
            let ui_family = if has("Segoe UI Variable Text") { "Segoe UI Variable Text" } else { "Segoe UI" }.to_string();
            // one copy of Inter for every window of the process (DirectWrite objects are free-threaded)
            static INTER: std::sync::Mutex<Option<crate::util::SendPtr<IDWriteFontCollection1>>> = std::sync::Mutex::new(None);
            let inter = {
                let mut g = INTER.lock().unwrap();
                if g.is_none() {
                    *g = Self::load_inter(&dw).map_err(|e| crate::util::log(&format!("text: Inter not loaded {e:?}"))).ok().map(crate::util::SendPtr);
                }
                g.as_ref().map(|p| p.0.clone())
            };
            let tnum = dw.CreateTypography().ok();
            if let Some(t) = &tnum {
                let _ = t.AddFontFeature(DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG_TABULAR_FIGURES, parameter: 1 });
            }
            Ok(TextSys { dw, ui_family, icon_family, formats: HashMap::new(), inter, tnum, cache: HashMap::new(), count: 0, frame: 0, lang_gen: fvlang::generation(), made: 0 })
        }
    }

    /// A font as a family name + where it is (Inter: the built-in collection), for drawing text elsewhere (captions
    /// burned into a copy).
    pub fn family_of(&self, f: Font) -> (String, Option<IDWriteFontCollection>) {
        match f {
            Font::Inter if self.inter.is_some() => ("Inter".into(), self.inter.clone().map(|c| c.into())),
            Font::Ui | Font::Inter => (self.ui_family.clone(), None),
            Font::Icons => (self.icon_family.clone(), None),
            Font::Named(i) => (FONT_NAMES.get(i as usize).copied().unwrap_or("Segoe UI").into(), None),
        }
    }

    /// After a language switch: everything laid out in the old language goes.
    fn follow_language(&mut self) {
        let g = fvlang::generation();
        if g != self.lang_gen {
            self.lang_gen = g;
            self.formats.clear();
            self.cache.clear();
            self.count = 0;
        }
    }

    fn format(&mut self, st: &TextStyle) -> Result<IDWriteTextFormat> {
        self.follow_language();
        let fk = (st.font, st.size.to_bits(), st.weight, st.align, st.wrap, st.ellipsis);
        if let Some(f) = self.formats.get(&fk) {
            return Ok(f.clone());
        }
        unsafe {
            let inter = if st.font == Font::Inter { self.inter.clone() } else { None };
            let fam = HSTRING::from(match st.font {
                Font::Inter if inter.is_some() => "Inter",
                Font::Ui | Font::Inter => self.ui_family.as_str(),
                Font::Icons => self.icon_family.as_str(),
                Font::Named(i) => FONT_NAMES.get(i as usize).copied().unwrap_or("Segoe UI"),
            });
            let coll: Option<IDWriteFontCollection> = inter.map(|c| c.into());
            let f = self.dw.CreateTextFormat(
                &fam,
                coll.as_ref(),
                DWRITE_FONT_WEIGHT(st.weight as i32),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                st.size,
                &HSTRING::from(fvlang::lang().locale()),
            )?;
            f.SetTextAlignment(match st.align {
                1 => DWRITE_TEXT_ALIGNMENT_CENTER,
                2 => DWRITE_TEXT_ALIGNMENT_TRAILING,
                _ => DWRITE_TEXT_ALIGNMENT_LEADING,
            })?;
            // whole words only: a word that doesn't fit stays whole (never one letter per line)
            f.SetWordWrapping(if st.wrap { DWRITE_WORD_WRAPPING_WHOLE_WORD } else { DWRITE_WORD_WRAPPING_NO_WRAP })?;
            if st.ellipsis && !st.wrap {
                let sign = self.dw.CreateEllipsisTrimmingSign(&f)?;
                let tr = DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, delimiter: 0, delimiterCount: 0 };
                f.SetTrimming(&tr, &sign)?;
            }
            self.formats.insert(fk, f.clone());
            Ok(f)
        }
    }

    /// A laid-out text, `max_w` wide at most (f32::INFINITY = as wide as it needs).
    pub fn layout(&mut self, text: &str, st: TextStyle, max_w: f32) -> Laid {
        self.follow_language();
        let mw = if max_w.is_finite() { (max_w.max(0.0) * 4.0).round() / 4.0 } else { 100000.0 };
        let (sk, mk) = (st.key(), mw.to_bits());
        let frame = self.frame;
        if let Some(v) = self.cache.get_mut(text) {
            if let Some(e) = v.iter_mut().find(|e| e.0 == sk && e.1 == mk) {
                e.2.used = frame;
                let l = e.2.laid.clone();
                if lint_on() {
                    let cut = self.lint_cut(&l, text, st, mw);
                    lint_note(&l, text, cut);
                }
                return l;
            }
        }
        let laid = self.make(text, &st, mw).unwrap_or_else(|_| self.make("", &st, 10.0).unwrap());
        self.made += 1;
        self.cache.entry(text.to_string()).or_default().push((sk, mk, Entry { laid: laid.clone(), used: frame }));
        self.count += 1;
        if lint_on() {
            let cut = self.lint_cut(&laid, text, st, mw);
            lint_note(&laid, text, cut);
        }
        laid
    }
    /// Tests (`Ui::lint`): a one-line text DirectWrite really cut (its last character is hidden behind the "...").
    /// DirectWrite's sizes describe the text after the cut, so `Laid::trimmed` misses most cuts ("Tri..." on a
    /// narrow trim bar, 20 Dec 2026); a width comparison called out texts that fit to the pixel.
    fn lint_cut(&mut self, l: &Laid, text: &str, st: TextStyle, mw: f32) -> bool {
        if st.wrap || mw >= 99999.0 || st.font == Font::Icons {
            return false;
        }
        let n = text.encode_utf16().count() as u32;
        if n == 0 {
            return false;
        }
        let (mut x, mut y, mut m) = (0.0f32, 0.0f32, DWRITE_HIT_TEST_METRICS::default());
        unsafe { l.layout.0.HitTestTextPosition(n - 1, false, &mut x, &mut y, &mut m).is_ok() && m.isTrimmed.as_bool() }
    }

    /// A wrapped text of several runs, at most `lines` lines (0 = all; cut with "…"). Cached like `layout`.
    pub fn rich(&mut self, runs: &[Run], st: TextStyle, max_w: f32, lines: usize) -> Laid {
        self.follow_language();
        let mut st = st;
        st.wrap = true;
        st.ellipsis = false;
        let mw = (max_w.max(10.0) * 4.0).round() / 4.0;
        // (the cache is keyed by text: the runs written out, which no plain text looks like)
        let mut id = format!("\u{1}{lines}");
        for r in runs {
            id.push_str(&format!("\u{1}{}{}\u{1}{}", r.bold as u8, r.size, r.text));
        }
        let (sk, mk) = (st.key(), mw.to_bits());
        let frame = self.frame;
        let hit = self.cache.get_mut(&id).and_then(|v| v.iter_mut().find(|e| e.0 == sk && e.1 == mk)).map(|e| {
            e.2.used = frame;
            e.2.laid.clone()
        });
        let laid = match hit {
            Some(l) => l,
            None => {
                let l = self.make_rich(runs, &st, mw, lines).unwrap_or_else(|_| self.make("", &st, 10.0).unwrap());
                self.made += 1;
                self.cache.entry(id).or_default().push((sk, mk, Entry { laid: l.clone(), used: frame }));
                self.count += 1;
                l
            }
        };
        if lint_on() {
            let all: String = runs.iter().map(|r| r.text.as_str()).collect();
            lint_note(&laid, &all, false);
        }
        laid
    }
    fn make_rich(&mut self, runs: &[Run], st: &TextStyle, max_w: f32, lines: usize) -> Result<Laid> {
        let mut text: String = runs.iter().map(|r| r.drawn()).collect();
        let set = |l: &IDWriteTextLayout| {
            let mut at = 0u32;
            for r in runs {
                let n = r.drawn().encode_utf16().count() as u32;
                let range = DWRITE_TEXT_RANGE { startPosition: at, length: n };
                unsafe {
                    if r.bold {
                        let _ = l.SetFontWeight(DWRITE_FONT_WEIGHT(600), range);
                    }
                    if r.size > 0.0 {
                        let _ = l.SetFontSize(r.size, range);
                    }
                }
                at += n;
            }
        };
        let mut l = self.make(&text, st, max_w)?;
        set(&l.layout.0);
        if lines > 0 {
            for i in 0..24 {
                let ll = Self::line_lengths(&l.layout.0);
                if ll.len() <= lines {
                    break;
                }
                // what fits, with "…" after it; a word less each time that is still too long
                let keep: u32 = ll[..lines].iter().sum();
                let u: Vec<u16> = text.encode_utf16().collect();
                let mut cut = String::from_utf16_lossy(&u[..(keep as usize).min(u.len())]).trim_end_matches(['\u{2026}', ' ']).to_string();
                if i > 0 {
                    match cut.rfind(' ') {
                        Some(k) if k > 0 => cut.truncate(k),
                        _ => {
                            cut.pop();
                        }
                    }
                }
                text = format!("{}\u{2026}", cut.trim_end());
                l = self.make(&text, st, max_w)?;
                set(&l.layout.0);
            }
        }
        let mut m = DWRITE_TEXT_METRICS::default();
        unsafe { l.layout.0.GetMetrics(&mut m)? };
        l.w = m.widthIncludingTrailingWhitespace.min(max_w);
        l.h = m.height;
        // (`make` reads it only for a text of one line; the sizes were set since, too)
        let mut lm = vec![DWRITE_LINE_METRICS::default(); m.lineCount.max(1) as usize];
        let mut n = 0;
        if unsafe { l.layout.0.GetLineMetrics(Some(&mut lm), &mut n) }.is_ok() {
            l.baseline = lm[0].baseline;
        }
        Ok(l)
    }

    /// A fresh layout that is not cached (text boxes while typing, with underlines).
    pub fn make(&mut self, text: &str, st: &TextStyle, max_w: f32) -> Result<Laid> {
        unsafe {
            let f = self.format(st)?;
            let w = wide(text);
            let l = self.dw.CreateTextLayout(&w, &f, max_w, 10000.0)?;
            self.features(&l, st, &w);
            let mut m = DWRITE_TEXT_METRICS::default();
            l.GetMetrics(&mut m)?;
            // no lone short word on the last line of wrapped text ("...when the pointer leaves the / window."): the
            // same text a little narrower, as long as it keeps its number of lines
            if st.wrap && m.lineCount >= 2 && max_w < 99999.0 {
                let last_alone = |l: &IDWriteTextLayout, lines: u32| -> bool {
                    let mut lm = vec![DWRITE_LINE_METRICS::default(); lines as usize];
                    let mut cnt = 0;
                    if l.GetLineMetrics(Some(&mut lm), &mut cnt).is_err() || cnt < 2 {
                        return false;
                    }
                    let start: u32 = lm[..cnt as usize - 1].iter().map(|x| x.length).sum();
                    let last = String::from_utf16_lossy(&w[(start as usize).min(w.len())..]);
                    let last = last.trim_matches(|c: char| c == '\0' || c.is_whitespace());
                    !last.is_empty() && !last.contains(' ') && last.chars().count() <= 14
                };
                if last_alone(&l, m.lineCount) {
                    let lines0 = m.lineCount;
                    let mut mw = max_w;
                    for _ in 0..8 {
                        mw *= 0.95;
                        let _ = l.SetMaxWidth(mw);
                        let mut m2 = DWRITE_TEXT_METRICS::default();
                        let _ = l.GetMetrics(&mut m2);
                        if m2.lineCount != lines0 {
                            let _ = l.SetMaxWidth(max_w);
                            let _ = l.GetMetrics(&mut m);
                            break;
                        }
                        if !last_alone(&l, m2.lineCount) {
                            m = m2;
                            break;
                        }
                        if mw < max_w * 0.72 {
                            let _ = l.SetMaxWidth(max_w);
                            let _ = l.GetMetrics(&mut m);
                            break;
                        }
                    }
                }
            }
            let mut lines = [DWRITE_LINE_METRICS::default(); 1];
            let mut n = 0;
            let _ = l.GetLineMetrics(Some(&mut lines), &mut n);
            // When the layout is wider than the text and aligned, the ink starts at m.left.
            let width = if st.align == 0 { m.widthIncludingTrailingWhitespace.min(max_w) } else { max_w };
            let trimmed = !st.wrap && m.widthIncludingTrailingWhitespace > max_w + 0.5;
            // single-line, left aligned texts are laid out again at their own width so centring by rect works
            let l = if st.align == 0 && !st.wrap && max_w >= 99999.0 {
                let l2 = self.dw.CreateTextLayout(&w, &f, width.ceil() + 1.0, 10000.0)?;
                self.features(&l2, st, &w);
                l2
            } else {
                l
            };
            let _ = l.GetMetrics(&mut m);
            let glyph = if st.font == Font::Icons { text.chars().next() } else { None };
            Ok(Laid { layout: SendPtr(l), w: width, h: m.height, baseline: lines[0].baseline, trimmed, glyph, size: st.size })
        }
    }

    /// Call once per drawn frame; drops layouts not used for ~10 s of frames.
    /// Even-width digits and letter spacing on a fresh layout (the whole text).
    /// Even-width digits go only on runs of digits: Inter's tabular feature also widens the hyphen and other signs
    /// ("Double - click", "2026 - 11 - 29").
    fn features(&self, l: &IDWriteTextLayout, st: &TextStyle, w: &[u16]) {
        let n = w.len();
        let range = DWRITE_TEXT_RANGE { startPosition: 0, length: n as u32 };
        unsafe {
            if st.tnum {
                if let Some(t) = &self.tnum {
                    let mut i = 0;
                    while i < n {
                        if (b'0' as u16..=b'9' as u16).contains(&w[i]) {
                            let s = i;
                            while i < n && (b'0' as u16..=b'9' as u16).contains(&w[i]) {
                                i += 1;
                            }
                            let _ = l.SetTypography(t, DWRITE_TEXT_RANGE { startPosition: s as u32, length: (i - s) as u32 });
                        } else {
                            i += 1;
                        }
                    }
                }
            }
            // A word with its stress shown (мне́ние): only the Segoe UI fonts are sure to put the mark on its vowel. The
            // built-in Inter has no rule for a mark on a Cyrillic letter and drew it over the next one (21 Dec 2026).
            let mark = |c: u16| matches!(c, 0x0300 | 0x0301);
            if !crate::util::flag("--stress-old") && !matches!(st.font, Font::Ui | Font::Icons) && w.iter().any(|&c| mark(c)) {
                let word = |c: u16| mark(c) || char::from_u32(c as u32).is_some_and(|c| c.is_alphabetic() || c == '-');
                let mut i = 0;
                while i < n {
                    let s = i;
                    while i < n && word(w[i]) {
                        i += 1;
                    }
                    if w[s..i].iter().any(|&c| mark(c)) {
                        let r = DWRITE_TEXT_RANGE { startPosition: s as u32, length: (i - s) as u32 };
                        let _ = l.SetFontCollection(None, r);
                        let _ = l.SetFontFamilyName(&HSTRING::from(self.ui_family.as_str()), r);
                    }
                    i = i.max(s + 1);
                }
            }
            if st.spacing != 0.0 {
                if let Ok(l1) = l.cast::<IDWriteTextLayout1>() {
                    let _ = l1.SetCharacterSpacing(0.0, st.spacing, 0.0, range);
                }
            }
        }
    }

    /// Inter from the bytes built into the exe (no install, no files on disk).
    fn load_inter(dw: &IDWriteFactory) -> Result<IDWriteFontCollection1> {
        static REGULAR: &[u8] = include_bytes!("../fonts/Inter-Regular.ttf");
        static SEMIBOLD: &[u8] = include_bytes!("../fonts/Inter-SemiBold.ttf");
        unsafe {
            let f5: IDWriteFactory5 = dw.cast()?;
            let loader = f5.CreateInMemoryFontFileLoader()?;
            f5.RegisterFontFileLoader(&loader)?;
            let b: IDWriteFontSetBuilder1 = f5.CreateFontSetBuilder()?;
            for data in [REGULAR, SEMIBOLD] {
                let file = loader.CreateInMemoryFontFileReference(&f5, data.as_ptr() as _, data.len() as u32, None)?;
                b.AddFontFile(&file)?;
            }
            let set = b.CreateFontSet()?;
            f5.CreateFontCollectionFromFontSet(&set)
        }
    }

    pub fn end_frame(&mut self) {
        self.frame += 1;
        if self.count > 400 {
            let f = self.frame;
            for v in self.cache.values_mut() {
                v.retain(|e| f - e.2.used < 1500);
            }
            self.cache.retain(|_, v| !v.is_empty());
            self.count = self.cache.values().map(|v| v.len()).sum();
        }
    }

    /// Caret / hit-test helpers on a layout.
    pub fn hit_point(l: &IDWriteTextLayout, x: f32, y: f32) -> u32 {
        unsafe {
            let (mut trailing, mut inside) = (BOOL(0), BOOL(0));
            let mut m = DWRITE_HIT_TEST_METRICS::default();
            if l.HitTestPoint(x, y, &mut trailing, &mut inside, &mut m).is_ok() {
                m.textPosition + if trailing.as_bool() { m.length } else { 0 }
            } else {
                0
            }
        }
    }
    /// The caret's place and line height at a text position (a wrapped, multi-line layout).
    pub fn caret_xyh(l: &IDWriteTextLayout, pos: u32) -> (f32, f32, f32) {
        unsafe {
            let (mut x, mut y) = (0.0f32, 0.0f32);
            let mut m = DWRITE_HIT_TEST_METRICS::default();
            if l.HitTestTextPosition(pos, false, &mut x, &mut y, &mut m).is_ok() { (x, m.top, m.height) } else { (0.0, 0.0, 16.0) }
        }
    }
    pub fn caret_x(l: &IDWriteTextLayout, pos: u32) -> f32 {
        unsafe {
            let (mut x, mut y) = (0.0f32, 0.0f32);
            let mut m = DWRITE_HIT_TEST_METRICS::default();
            if l.HitTestTextPosition(pos, false, &mut x, &mut y, &mut m).is_ok() { x } else { 0.0 }
        }
    }
    /// The length of each line of a layout (UTF-16 units, the line break included).
    pub fn line_lengths(l: &IDWriteTextLayout) -> Vec<u32> {
        unsafe {
            let mut n = 0u32;
            let _ = l.GetLineMetrics(None, &mut n);
            let mut v = vec![DWRITE_LINE_METRICS::default(); n as usize];
            if n > 0 && l.GetLineMetrics(Some(&mut v), &mut n).is_ok() { v.iter().map(|m| m.length).collect() } else { Vec::new() }
        }
    }
    /// `text` cut to fit `lines` lines at `w` wide, with "…" where it was cut (as it is when it fits).
    pub fn fit_lines(&mut self, text: &str, st: TextStyle, w: f32, lines: usize) -> String {
        let mut st = st;
        st.wrap = true;
        st.ellipsis = false;
        let l = self.layout(text, st, w);
        let ll = Self::line_lengths(&l.layout.0);
        if ll.len() <= lines {
            return text.to_string();
        }
        let keep: u32 = ll[..lines].iter().sum();
        let u: Vec<u16> = text.encode_utf16().collect();
        let mut cut = String::from_utf16_lossy(&u[..(keep as usize).min(u.len())]).trim_end().to_string();
        for _ in 0..12 {
            let c = format!("{cut}\u{2026}");
            let l = self.layout(&c, st, w);
            if Self::line_lengths(&l.layout.0).len() <= lines || cut.is_empty() {
                return c;
            }
            // a word less (or a few characters of a long one)
            match cut.trim_end().rfind(' ') {
                Some(i) if i > 0 => cut.truncate(i),
                _ => {
                    let n = cut.chars().count().saturating_sub(3);
                    cut = cut.chars().take(n).collect();
                }
            }
        }
        format!("{cut}\u{2026}")
    }
    /// Boxes (x, y, w, h) a text range takes, over every line it spans (layout coordinates).
    pub fn range_rects(l: &IDWriteTextLayout, start: u32, len: u32) -> Vec<(f32, f32, f32, f32)> {
        unsafe {
            let mut n = 0u32;
            let _ = l.HitTestTextRange(start, len, 0.0, 0.0, None, &mut n);
            let mut v = vec![DWRITE_HIT_TEST_METRICS::default(); n as usize];
            if n > 0 && l.HitTestTextRange(start, len, 0.0, 0.0, Some(&mut v), &mut n).is_ok() {
                v.iter().map(|m| (m.left, m.top, m.width, m.height)).collect()
            } else {
                Vec::new()
            }
        }
    }
    /// Selection rectangles (x, w) on a single line.
    pub fn range_x(l: &IDWriteTextLayout, start: u32, len: u32) -> Vec<(f32, f32)> {
        unsafe {
            let mut n = 0u32;
            let _ = l.HitTestTextRange(start, len, 0.0, 0.0, None, &mut n);
            let mut v = vec![DWRITE_HIT_TEST_METRICS::default(); n as usize];
            if n > 0 && l.HitTestTextRange(start, len, 0.0, 0.0, Some(&mut v), &mut n).is_ok() {
                v.iter().map(|m| (m.left, m.width)).collect()
            } else {
                Vec::new()
            }
        }
    }
}
