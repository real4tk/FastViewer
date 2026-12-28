// Settings (phase 3): a rail of pages, a search box that finds any setting by its words, the look picker (every look
// live on the current picture) and the Custom look editor (live preview, a highlight of what a colour changes, undo /
// redo, a colour picker with an eyedropper, ready palettes, .fvlook import with one-click undo, export).
//
// Rows are added through `B::on`: on a normal page only that page's rows; while searching, every row whose words match
// (with its page's name above the first one). A setting that changes nothing in the current look is never added.
use super::*;
use crate::looks::{self, CustomLook, GROUPS, PARTS};
use crate::theme::{Glass, MotionStyle};
use crate::util::Color;

#[path = "viewer_about.rs"]
pub(super) mod about;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Page {
    #[default]
    Appearance,
    Custom,
    Buttons,
    Viewing,
    Videos,
    Keyboard,
    Mouse,
    Speed,
    DefaultApp,
    Updates,
    About,
}

impl Page {
    pub const ALL: [Page; 11] = [Page::Appearance, Page::Custom, Page::Buttons, Page::Viewing, Page::Videos, Page::Keyboard, Page::Mouse, Page::Speed, Page::DefaultApp, Page::Updates, Page::About];
    pub fn name(self) -> &'static str {
        match self {
            Page::Appearance => fvlang::t("page.appearance"),
            Page::Custom => fvlang::t("page.custom"),
            Page::Buttons => fvlang::t("page.buttons"),
            Page::Keyboard => fvlang::t("page.keyboard"),
            Page::Viewing => fvlang::t("page.viewing"),
            Page::Videos => fvlang::t("page.videos"),
            Page::Mouse => fvlang::t("page.mouse"),
            Page::Speed => fvlang::t("page.speed"),
            Page::DefaultApp => fvlang::t("page.defaultApp"),
            Page::Updates => fvlang::t("page.updates"),
            Page::About => fvlang::t("page.about"),
        }
    }
    pub fn icon(self) -> char {
        match self {
            Page::Appearance => '\u{E790}',
            Page::Custom => '\u{E771}',
            Page::Buttons => '\u{E8B0}',
            Page::Keyboard => '\u{E765}',
            Page::Viewing => '\u{E7F9}',
            Page::Videos => '\u{E714}',
            Page::Mouse => '\u{E962}',
            Page::Speed => '\u{E945}',
            Page::DefaultApp => '\u{E8A7}',
            Page::Updates => '\u{F1E5}',
            Page::About => '\u{E946}',
        }
    }
}

/// Settings controls that are not one plain setting.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum SetAct {
    /// The Glass slider (Settings > Appearance).
    Glass,
    /// A row's "More" / "Less" link (index into `SetState.more_rows`).
    More(u16),
    Nav,
    PageDrop,
    Search,
    Look(LookId),
    EdNew,
    EdNewBase,
    EdName,
    EdBase,
    EdMode,
    EdFont,
    EdWeight,
    EdRound,
    EdRoundReset,
    EdBars,
    EdSee,
    EdIcons,
    EdMotion,
    EdSpeed,
    EdShowAll,
    EdShade,
    EdGroup(u8),
    EdGroupReset(u8),
    EdPart(u16),
    EdPartReset(u16),
    Palette(u8),
    Export,
    Import,
    StartOver,
    Undo,
    Redo,
    PkPad(u8),
    PkHex,
    PkReady(u8),
    PkOriginal,
    PkEye,
    PkClose,
    NoticeUndo,
    /// A suggested word under "nothing found".
    Suggest(u8),
    /// A key box on the Keyboard page: (action, box 0 / 1).
    KeyBox(u8, u8),
    KeysReset,
    /// A mouse button's drop-down: 0 back, 1 forward, 2 middle, 3 double-click.
    Mouse(u8),
    MouseClick,
    /// The bar editor (Buttons): a pill's switch; a button's switch / up / down (pill, row); ready sets; reset;
    /// the edit mode over the picture.
    BarPill(u8),
    BarItem(u8, u8),
    BarUp(u8, u8),
    BarDown(u8, u8),
    BarPreset(u8),
    BarReset,
    BarEdit,
    /// The "..." menus' editor: (video menu?, row).
    MenuSw(bool, u8),
    MenuUp(bool, u8),
    MenuDown(bool, u8),
    MenuReset,
    GoPage(u8),
    /// Settings > About (viewer_about.rs, FastViewer2-health): Show all / Show less, Copy diagnostics.
    StatsMore,
    CopyDiagnostics,
    /// An add-on row's button: Download / Cancel / Remove.
    Addon(fvcaptions::AddonId),
    /// Learning words (viewer_words.rs): an older dictionary's Remove; the Yandex key's box, Check, Forget; My words.
    AddonRemove(fvcaptions::AddonId),
    YandexKey,
    YandexCheck,
    YandexForget,
    OpenWords,
    /// Updates, Default app and About (FastViewer2-system, phase 4d).
    AutoUpdate,
    CheckNow,
    UpdateNow,
    GoBack,
    AssocAdd,
    AssocRemove,
    DefaultApps,
    CopyReport,
}

/// A look as it was (for undo): the look, dark/light and the Custom look's lines.
#[derive(Clone, PartialEq, Debug)]
pub struct Snap {
    look: String,
    mode: u32,
    custom: Option<CustomLook>,
}

/// The open colour picker.
pub struct Picker {
    card: Id,
    /// The parts it colours (a main colour sets several) and the key prefix ("Dark." / "Light.").
    parts: Vec<&'static str>,
    hsva: (f32, f32, f32, f32),
    original: Color,
    pads: [Id; 3],
    hex: Id,
    swatch: Id,
    /// The look before the drag that is going on (one undo step per drag).
    drag_snap: Option<Snap>,
}

#[derive(Default)]
pub struct SetState {
    /// About: fresh stats were asked for since Settings opened; every tile shown (Show all).
    pub stats_asked: bool,
    pub stats_all: bool,
    /// Settings is being rebuilt (not opened): the About page doesn't ask for fresh stats again.
    pub rebuilding: bool,
    /// Settings was opened from the mini player, which went to the normal window for it: back when Settings closes.
    pub back_to_mini: bool,
    /// The Custom look editor's font list as shown (only installed fonts).
    pub fonts: Vec<String>,
    pub cur: Page,
    pub query: String,
    pub extra: Vec<(Id, SetAct)>,
    /// The add-on rows' status words and filling lines (they follow a download without a rebuild).
    pub addon_rows: Vec<(fvcaptions::AddonId, Id, Id)>,
    /// The Yandex key's row: Check, Forget, the line under them; the key as it was when typing in its box began.
    pub key_row: Option<(Id, Id, Id)>,
    pub key_before: Option<String>,
    /// Rows whose whole explanation is open ("More" clicked), by label; the rows with a link in this build.
    pub more_open: Vec<String>,
    pub more_rows: Vec<String>,
    pub search: Option<Id>,
    /// The Glass slider's holder: a floating glass pill while the slider is dragged (`glass_preview`).
    pub glass_holder: Option<Id>,
    /// The Glass slider is being dragged: Settings steps back so the bars and the picture show the glass live.
    pub glass_preview: bool,
    /// When the holder's own layer goes again (after Settings came back).
    pub glass_drop_at: Option<f64>,
    /// The editor's live preview card.
    pub preview: Option<Id>,
    /// Editor rows (row, the parts its colour sets): pointing at one flashes those parts.
    pub rows: Vec<(Id, Vec<&'static str>)>,
    /// Swatches (node, parts): their colour follows the look.
    pub swatches: Vec<(Id, Vec<&'static str>)>,
    pub show_all: bool,
    /// Settings was built with the icon-only rail (a resize across 820 rebuilds it).
    pub icon_rail: bool,
    pub undo: Vec<Snap>,
    pub redo: Vec<Snap>,
    pub picker: Option<Picker>,
    /// Waiting for a click on the picture (the eyedropper).
    pub eyedrop: bool,
    /// Parts flashing and since when; the token set without the flash.
    pub flash: Option<(Vec<&'static str>, f64)>,
    pub flash_base: Option<crate::theme::Theme>,
    /// The flash's strength last drawn (redraw only when it moved), and the parts that already flashed.
    pub flash_k: f32,
    pub flashed: Option<Vec<&'static str>>,
    /// "Using <look>" notice with its Undo button, and when it goes.
    pub notice: Option<(Id, Id, f64)>,
    /// An import waiting for "Use it" (the dialog, the look, lines left out, the file).
    pub import: Option<(Id, CustomLook, usize, PathBuf)>,
    /// The Buttons page as built: each pill's id and its rows' buttons; the two menus' rows (item ids).
    pub bar_rows: Vec<(String, Vec<super::bars::Item>)>,
    pub menu_rows: [Vec<String>; 2],
}

/// The flash's strength `t` seconds after it started (None = over): a quick rise (90 ms, decelerating), a short hold,
/// then a soft fall (320 ms). Reduced: a plain shorter fade; Off: on for 0.35 s, then off.
fn flash_curve(t: f64, mode: crate::theme::MotionMode) -> Option<f32> {
    use crate::theme::MotionMode as M;
    let t = t as f32;
    let (rise, hold, fall) = match mode {
        M::Off => (0.0, 0.35, 0.0),
        M::Reduced => (0.06, 0.12, 0.2),
        _ => (0.09, 0.14, 0.32),
    };
    if t >= rise + hold + fall {
        return None;
    }
    Some(if t < rise {
        let x = t / rise;
        1.0 - (1.0 - x).powi(3)
    } else if t < rise + hold {
        1.0
    } else {
        let x = (t - rise - hold) / fall;
        // ease in-out back to the real colour
        1.0 - x * x * (3.0 - 2.0 * x)
    })
}

/// Halo's leading icon for a Settings row (line icons in icons.rs).
/// "Soft shade behind bars": label, description, search words (the Custom look editor and Appearance).
const SHADE: (&str, &str, &str) = (
    "Soft shade behind bars",
    "Keeps the text on see-through top and bottom bars readable over bright pictures. Shows and hides with the controls.",
    "shade shadow fade gradient dark bars readable scrim see-through transparent",
);

fn row_icon(label: &str) -> Option<char> {
    // (the table below is by English label: a label in another language is looked up by its English)
    // ("Go back to FastViewer 1.33" holds a version: matched by its words before the version, in the language shown)
    let go_back = fvlang::tf("upd.goBackRow", &[("v1", "\u{1}")]);
    let go_back = go_back.split('\u{1}').next().unwrap_or("").trim_end();
    if !go_back.is_empty() && label.starts_with(go_back) {
        return Some('\u{E7A7}');
    }
    let label = fvlang::english_of(label);
    Some(match label {
        "Soft shade behind bars" => '\u{F1B8}',
        "Dark or light" => '\u{E793}',
        "Language" => '\u{E774}',
        "Glow around the main button" => '\u{E706}',
        "Glass" => '\u{E81E}',
        "Time and photo counter" => '\u{F1BA}',
        "Position line at the bottom" => '\u{E76F}',
        "Animations" => '\u{F1BB}',
        "Fade in new windows" => '\u{E737}',
        "Order" => '\u{E8CB}',
        "Show" => '\u{E71C}',
        "Go back to the start after the last file" => '\u{F1BC}',
        "Slideshow speed" => '\u{E786}',
        "Hide controls after" => '\u{E916}',
        "Ask before deleting" => '\u{F1BD}',
        "Mouse wheel zooms" => '\u{F1BE}',
        "Show small photos at actual size" => '\u{F1BF}',
        "Also save rotation to the file" => '\u{F1B5}',
        "Play videos and songs automatically" => '\u{F1C0}',
        "Repeat" => '\u{E8EE}',
        "Same pitch at any speed" => '\u{EC4F}',
        "Continue where you left off" => '\u{E81C}',
        "Even out volume" => '\u{F1AE}',
        "Volume button in the mini player" => '\u{F1C1}',
        "Play button in the middle" => '\u{F1DC}',
        "Dim video while controls are showing" => '\u{F1DD}',
        "Hide controls on a paused video too" => '\u{F1DE}',
        "When a video ends" => '\u{F1AA}',
        "Skip back (seconds)" => '\u{E892}',
        "Skip forward (seconds)" => '\u{E893}',
        "Double-click the picture" => '\u{F1C2}',
        "Middle button" => '\u{E962}',
        "Mouse wheel" => '\u{F1C3}',
        "Back button" => '\u{E72B}',
        "Forward button" => '\u{F1C4}',
        "Click a video" => '\u{F1C5}',
        "Thumbnail strip" => '\u{F1B3}',
        "Show tips when pointing at a button" => '\u{F1C6}',
        "Buttons on the bars" => '\u{F1C7}',
        "Choose and order the menu items" => '\u{E712}',
        "Reset the menus" => '\u{F1D1}',
        "Keyboard shortcuts" => '\u{E765}',
        "Load ahead" => '\u{F1C8}',
        "Keep running in the background" => '\u{E7E8}',
        "Free up memory when minimized" => '\u{F1C9}',
        "Make your own look" => '\u{E771}',
        "Accent" => '\u{F1D3}',
        "Background" => '\u{F1D7}',
        "Pages" => '\u{F1D8}',
        "Cards and menus" => '\u{F1D4}',
        "Text" => '\u{F1D5}',
        "Secondary text" => '\u{F1D6}',
        "Settings file" => '\u{F1D2}',
        "Show FastViewer in Open with" => '\u{E8A7}',
        "Make FastViewer the default" => '\u{E73E}',
        "Opens with FastViewer" => '\u{F1E4}',
        "Check for updates automatically" => '\u{F1E5}',
        "Check for updates now" => '\u{E72C}',
        "Error report" => '\u{E7BA}',
        "Keep on top" => '\u{E718}',
        // (rows added in phase 5 without one; seticons found them, 19 Dec)
        "Fade between files" => '\u{E8AB}',
        "Screen" => '\u{E7F9}',
        "The rotate button turns" => '\u{E7AD}',
        "Keep a health log" => '\u{E95E}',
        "Credits" => '\u{F1E3}',
        l if l.starts_with("Go back to FastViewer") => '\u{E7A7}',
        "Import a look" => '\u{E896}',
        "Share your look" => '\u{EDE1}',
        "Colors for" => '\u{F1CF}',
        "Start from a palette" => '\u{E790}',
        "Font" => '\u{E8D2}',
        "Page title weight" => '\u{F1CB}',
        "Corner roundness" => '\u{F1CC}',
        "Bars" => '\u{F1B9}',
        "See-through window" => '\u{F1CD}',
        "Icons" => '\u{E7F9}',
        "Motion style" => '\u{F1D0}',
        "Animation speed" => '\u{F1CE}',
        "Show subtitles" => '\u{E7F0}',
        "Subtitle size" => '\u{E8D2}',
        "Automatic captions" => '\u{E720}',
        "Better quality captions" => '\u{EC4A}',
        "Faster captions (Parakeet)" => '\u{E945}',
        "Caption engine" => '\u{E713}',
        "Language spoken in your videos" => '\u{E767}',
        "English translation" => '\u{E8AB}',
        "Subtitles in two languages" => '\u{E81E}',
        "Word dictionary" => '\u{E82D}',
        "Click words in subtitles" => '\u{E8B0}',
        "Pause while pointing at subtitles" => '\u{E769}',
        "Translate Russian words into" => '\u{F1E6}',
        "Translate English words into" => '\u{F1E7}',
        "Translate the whole line" => '\u{F1E8}',
        "Yandex API key" => '\u{E71B}',
        "My words" => '\u{E734}',
        _ if label.starts_with("FastViewer") => '\u{E946}',
        // Keyboard: each action's own icon
        _ => return crate::keys::ACTIONS.iter().find(|a| a.label_en == label).map(|a| a.icon),
    })
}

/// (4d: one short line, the rest behind More) Rows with a long explanation show this line and a "More"
/// link; the whole text opens in place and "Less" folds it (1.x 1.23's SecondaryText). By row label. Rows not listed
/// fold at their first sentence when the text is longer than FOLD_AT characters. Searching shows the whole text.
/// Settings > Default app and Updates: the long explanations (folded behind "More").
const ADD_DESC: &str = "Adds FastViewer to Open with and to Windows' Default apps, for photos, videos and songs. Move FastViewer to its permanent folder first.";
const AUTO_DESC: &str = "When FastViewer starts, it looks for a newer version on GitHub, at most once a day. Nothing is installed until you click \u{201C}Update now\u{201D}, and your settings stay.";

const SHORT: [(&str, &str); 19] = [
    ("Show FastViewer in Open with", "Adds FastViewer to Open with and Default apps."),
    ("Check for updates automatically", "At most once a day. Nothing is installed until you click."),
    ("Credits", "What FastViewer is built with, and the licenses."),
    ("Soft shade behind bars", "Keeps the text on see-through bars readable."),
    ("Buttons on the bars", "Choose and order each bar's buttons, or turn a whole bar off."),
    ("Choose and order the menu items", "Switch items off, or move them up and down."),
    ("Keyboard shortcuts", "Two keys per action: click a box, then press the new key."),
    ("Show subtitles", "Finds a .srt or .vtt file with the same name as the video."),
    ("Automatic captions", "Listens to a video or song and writes its subtitles. Works offline after a one-time download."),
    ("Better quality captions", "Gets more words right, but takes longer."),
    ("Faster captions (Parakeet)", "About 6 times faster than Better quality captions, for 25 European languages."),
    ("Caption engine", "Automatic uses Parakeet for the languages it knows, and Whisper for the rest."),
    ("English translation", "Translates subtitles into English. Works offline after a one-time download."),
    ("Subtitles in two languages", "The original on top, English below it."),
    ("Share your look", "Save your look as a small file, or use someone else's."),
    ("Make your own look", "Change any look's colors, font, corners and motion."),
    ("Word dictionary", "Click a word in the subtitles for its meaning. A one-time download."),
    ("Translate the whole line", "The card also shows the word's whole line, translated."),
    ("Yandex API key", "Your own key from Yandex Cloud, kept encrypted on this PC."),
];
const FOLD_AT: usize = 110;

/// The short line of a row's explanation, when it has a longer one behind "More".
fn short_of(label: &str, desc: &str) -> Option<String> {
    if desc.is_empty() {
        return None;
    }
    if let Some((_, s)) = SHORT.iter().find(|(l, _)| fvlang::tr(l) == label) {
        let s = fvlang::tr(s);
        return (s.len() < desc.len()).then(|| s.to_string());
    }
    if desc.chars().count() <= FOLD_AT {
        return None;
    }
    let end = desc.find(". ").map(|i| i + 1)?;
    (end < desc.len()).then(|| desc[..end].to_string())
}

/// Words offered when a search finds nothing.
const BARS_HELP: &str = "Choose and order each bar's buttons, or turn a whole bar off. Buttons you take off still work with their keys and are in the \u{201C}...\u{201D} menus under Hidden buttons. Looks with the same kind of bars share these choices. A look file doesn't include them.";
const MENUS_HELP: &str = "Switch off the items you don't need, or move them up and down. Their keys keep working. Settings always stays at the bottom of the top menu. The right-click menu follows these choices.";
const KEYS_HELP: &str = "Every action can have two keys. Click a box, then press the new key, alone or with Ctrl, Shift or Alt. Esc cancels, Delete removes the key. A key that another action already has moves to the new one. Esc always goes back and can't be changed.";
const SUGGEST: [&str; 5] = ["loop", "pitch", "dark", "volume", "memory"];

/// Where the typed words show in `text` (UTF-16 start, length): a word that starts with a typed word, else (3+
/// letters) the typed word inside a word. Overlaps merged.
fn match_ranges(q: &[String], text: &str) -> Vec<(u32, u32)> {
    let low = text.to_lowercase();
    // lower-casing can change lengths (rare letters): marks only when it didn't
    if low.len() != text.len() {
        return Vec::new();
    }
    let u16_at = |b: usize| text[..b].encode_utf16().count() as u32;
    let mut out: Vec<(usize, usize)> = Vec::new();
    let starts: Vec<usize> = low.char_indices().filter(|(i, c)| c.is_alphanumeric() && low[..*i].chars().last().map(|p| !p.is_alphanumeric()).unwrap_or(true)).map(|(i, _)| i).collect();
    for w in q {
        let mut hit = false;
        for &s in &starts {
            if low[s..].starts_with(w.as_str()) {
                out.push((s, s + w.len()));
                hit = true;
            }
        }
        if !hit && w.chars().count() >= 3 {
            let mut from = 0;
            while let Some(p) = low[from..].find(w.as_str()) {
                out.push((from + p, from + p + w.len()));
                from += p + w.len();
            }
        }
    }
    out.sort();
    let mut merged: Vec<(usize, usize)> = Vec::new();
    for (a, b) in out {
        match merged.last_mut() {
            Some(l) if a <= l.1 => l.1 = l.1.max(b),
            _ => merged.push((a, b)),
        }
    }
    merged.into_iter().map(|(a, b)| (u16_at(a), u16_at(b) - u16_at(a))).collect()
}

/// Search: every typed word must start a word of the row's text (3+ letters may sit inside one: "pitch").
fn matches(q: &[String], hay: &str) -> bool {
    let hay = hay.to_lowercase();
    let words: Vec<&str> = hay.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
    q.iter().all(|w| words.iter().any(|x| x.starts_with(w.as_str())) || (w.chars().count() >= 3 && hay.contains(w.as_str())))
}

/// The page builder: adds the rows that belong on screen.
struct B {
    sc: Id,
    stacked: bool,
    q: Vec<String>,
    page: Page,
    last: Option<Page>,
    found: usize,
    map: Vec<(Id, SetKey)>,
    extra: Vec<(Id, SetAct)>,
    /// Rows added (Ink puts a hairline before every row but the first).
    rows: usize,
    /// The card the next row joins (rows that belong together share one; `gap` starts a new one).
    card: Id,
    gap: bool,
    /// Search: the hidden words a row was found by when none of its shown words matched ("loop" finds Repeat).
    tag: Option<String>,
    /// Rows whose whole explanation is open, and the rows given a More / Less link in this build.
    more_open: Vec<String>,
    more_rows: Vec<String>,
    /// About how wide a row's words and its control are together (the window's width less the rail and paddings):
    /// a control that would leave the words less than `WORDS_MIN` goes under them instead (`fit`).
    row_w: f32,
}

/// The least room a row's label and explanation keep beside its control (4d: Russian's three-choice rows left
/// "Кнопка воспроизведения в центре" a one-word-wide strip).
const WORDS_MIN: f32 = 200.0;

impl B {
    /// Should a row of `page` with these words be added? (Search: adds its page's name above the first match.)
    fn on(&mut self, ui: &mut Ui, page: Page, label: &str, desc: &str, words: &str) -> bool {
        if self.q.is_empty() {
            return page == self.page;
        }
        if !matches(&self.q, &format!("{label} {desc} {words} {}", page.name())) {
            return false;
        }
        // found only by its hidden words: they are shown under the row, marked
        self.tag = None;
        if match_ranges(&self.q, label).is_empty() && match_ranges(&self.q, desc).is_empty() {
            let hits: Vec<&str> = words.split_whitespace().filter(|k| match_ranges(&self.q, k).first().map(|r| r.0 == 0).unwrap_or(false)).take(3).collect();
            if !hits.is_empty() {
                self.tag = Some(hits.join(", "));
            }
        }
        if self.last != Some(page) {
            // the page's name over its results: its rail icon and a small heading (capitals in Halo / Ink)
            ui.add(self.sc, Kind::Spacer, Style::leaf().h(Size::Px(if self.last.is_some() { 16.0 } else { 0.0 })));
            let hr = ui.add(self.sc, Kind::Spacer, Style::row().gap(8.0).align(Align::Center).pad(4.0, 0.0, 0.0, 2.0));
            ui.add(hr, Kind::Label { text: page.icon().to_string(), role: TextRole::HeadingIcon, wrap: false }, Style::leaf());
            ui.add(hr, Kind::Label { text: page.name().into(), role: TextRole::Heading, wrap: false }, Style::leaf());
            self.last = Some(page);
            self.rows = 0;
        }
        self.found += 1;
        true
    }
    /// Halo's icon before a row: only where it is the button the row is about (the Keyboard page).
    pub(super) fn icons(&self) -> bool {
        self.last.unwrap_or(self.page) == Page::Keyboard || crate::util::flag("--set-cards-old")
    }
    /// Search: "Matches: loop" under a row found by a hidden word.
    fn add_tag(&mut self, ui: &mut Ui, parent: Id, indent: f32) {
        if let Some(tag) = self.tag.take() {
            let text = fvlang::tf("set.matches", &[("tag", &tag.to_string())]);
            let parent = if indent > 0.0 {
                let dr = ui.add(parent, Kind::Spacer, Style::row().w(Size::Fill(1.0)));
                ui.add(dr, Kind::Spacer, Style::leaf().w(Size::Px(indent)));
                dr
            } else {
                parent
            };
            let l = ui.add(parent, Kind::Label { text: text.clone(), role: TextRole::Secondary, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
            self.mark(ui, l, &text);
        }
    }
    /// Search: the matched words in this text get marked.
    fn mark(&self, ui: &mut Ui, id: Id, text: &str) {
        if !self.q.is_empty() {
            let r = match_ranges(&self.q, text);
            if !r.is_empty() {
                ui.marks.insert(id, r);
            }
        }
    }
    fn heading(&mut self, ui: &mut Ui, page: Page, t: &str) {
        if self.q.is_empty() && page == self.page {
            self.rows = 0;
            ui.add(self.sc, Kind::Spacer, Style::leaf().h(Size::Px(10.0)));
            ui.add(self.sc, Kind::Label { text: t.into(), role: TextRole::Subtitle, wrap: false }, Style::leaf());
        }
    }
    /// Where a row goes: a card (Halo's glass cards, 1.x's Settings cards), a hairline-separated row (Ink), or plain.
    fn holder(&mut self, ui: &mut Ui) -> Id {
        let t = &ui.theme;
        if t.select_inverse {
            // Ink: rows separated by hairlines, no boxes (DIRECTION §4)
            if self.rows > 0 {
                ui.add(self.sc, Kind::Panel { fill: Fill::Divider, radius: 0.0, edge: false, shadow: false }, Style::leaf().w(Size::Fill(1.0)).h(Size::Px(1.0)));
            }
            self.rows += 1;
            return self.sc;
        }
        if t.card.a > 0.01 {
            let rad = t.r_card;
            self.rows += 1;
            let pv = if t.row_icons { 12.0 } else { 8.0 };
            return ui.add(self.sc, Kind::Panel { fill: Fill::Card, radius: rad, edge: true, shadow: false }, Style::col().w(Size::Fill(1.0)).pad(16.0, pv, 16.0, pv).gap(2.0));
        }
        self.rows += 1;
        self.sc
    }
    /// The next row starts a new group (not while searching: there a page's results are one group).
    fn gap(&mut self) {
        self.gap = self.q.is_empty();
    }
    /// Where a row goes: with the rows before it in one card, a hairline between (24 Dec 2026, PLAYERS.md 10: every
    /// row had a card and an icon of its own, so nothing stood out; `--set-cards-old`). Anything else added to the
    /// page in between ends the group by itself.
    fn row_holder(&mut self, ui: &mut Ui) -> Id {
        let gap = std::mem::take(&mut self.gap) && self.rows > 0;
        if crate::util::flag("--set-cards-old") {
            return self.holder(ui);
        }
        let boxed = ui.theme.card.a > 0.01 && !ui.theme.select_inverse;
        if !boxed {
            if gap {
                ui.add(self.sc, Kind::Spacer, Style::leaf().h(Size::Px(14.0)));
                self.rows = 0;
            }
            return self.holder(ui);
        }
        if !gap && self.card != 0 && ui.n(self.sc).children.last() == Some(&self.card) {
            ui.add(self.card, Kind::Panel { fill: Fill::Divider, radius: 0.0, edge: false, shadow: false }, Style::leaf().w(Size::Fill(1.0)).h(Size::Px(1.0)));
            self.rows += 1;
            return self.card;
        }
        self.card = self.holder(ui);
        ui.nm(self.card).style.gap = 6.0;
        self.card
    }
    /// A row: label and description on the left, the control on the right (under them when narrow).
    fn row(&mut self, ui: &mut Ui, label: &str, desc: &str) -> Id {
        let h = self.row_holder(ui);
        let pad = if ui.theme.select_inverse { 10.0 } else { 4.0 };
        let r = if self.stacked {
            ui.add(h, Kind::Spacer, Style::col().w(Size::Fill(1.0)).gap(8.0).align(Align::Start).pad(0.0, pad, 0.0, pad + 4.0))
        } else {
            ui.add(h, Kind::Spacer, Style::row().w(Size::Fill(1.0)).gap(16.0).align(Align::Center).pad(0.0, pad, 0.0, pad))
        };
        if ui.theme.row_icons && !self.stacked && self.icons() {
            // Halo: a leading icon (an empty slot keeps rows without one aligned)
            let ic = row_icon(label).map(|c| c.to_string()).unwrap_or_default();
            ui.add(r, Kind::Label { text: ic, role: TextRole::RowIcon, wrap: false }, Style::leaf().w(Size::Px(20.0)));
        }
        let col = ui.add(r, Kind::Spacer, Style::col().w(Size::Fill(1.0)).gap(2.0));
        let l = ui.add(col, Kind::Label { text: label.into(), role: TextRole::Body, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
        self.mark(ui, l, label);
        self.desc(ui, col, label, desc);
        self.add_tag(ui, col, 0.0);
        r
    }
    /// A row's explanation: one short line and "More" when it is long (the whole text and "Less" once opened); a
    /// line after a line break (an add-on's note) always shows.
    fn desc(&mut self, ui: &mut Ui, col: Id, label: &str, desc: &str) {
        if desc.is_empty() {
            return;
        }
        let (main, tail) = match desc.split_once('\n') {
            Some((a, b)) => (a, Some(b)),
            None => (desc, None),
        };
        let short = if self.q.is_empty() { short_of(label, main) } else { None };
        match short {
            None => {
                let d = ui.add(col, Kind::Label { text: desc.into(), role: TextRole::Secondary, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
                self.mark(ui, d, desc);
                return;
            }
            Some(short) => {
                let open = self.more_open.iter().any(|l| l == label);
                let i = self.more_rows.len() as u16;
                self.more_rows.push(label.to_string());
                let (link, tip) = if open { (fvlang::t("set.less"), fvlang::tf("set.lessName", &[("label", &label.to_string())])) } else { (fvlang::t("bar.more"), fvlang::tf("set.moreName", &[("label", &label.to_string())])) };
                // one node: the explanation with the link word after its last word (a click anywhere on it)
                let text = format!("{}\u{1F}{link}", if open { main } else { short.as_str() });
                let b = ui.add(col, Kind::Button { label: text, icon: None, look: BtnLook::Link, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Fill(1.0)));
                ui.set_name(b, &tip, if open { "" } else { main });
                self.extra.push((b, SetAct::More(i)));
            }
        }
        if let Some(t) = tail {
            ui.add(col, Kind::Label { text: t.into(), role: TextRole::Secondary, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
        }
    }
    fn seg(&mut self, ui: &mut Ui, page: Page, label: &str, desc: &str, words: &str, opts: &[&str], sel: usize, k: SetKey) {
        if !self.on(ui, page, label, desc, words) {
            return;
        }
        let r = self.row(ui, label, desc);
        let id = self.seg_or_dd(ui, r, opts, sel);
        self.fit(ui, r, id);
        ui.set_name(id, label, desc);
        self.map.push((id, k));
    }
    fn sw(&mut self, ui: &mut Ui, page: Page, label: &str, desc: &str, words: &str, on: bool, k: SetKey) {
        if !self.on(ui, page, label, desc, words) {
            return;
        }
        let id = self.sw_raw(ui, label, desc, on);
        self.map.push((id, k));
    }
    /// A switch row that acts itself (a Custom look key), after `on` said it is shown.
    fn sw_act(&mut self, ui: &mut Ui, label: &str, desc: &str, on: bool, a: SetAct) {
        let id = self.sw_raw(ui, label, desc, on);
        self.extra.push((id, a));
    }
    fn sw_raw(&mut self, ui: &mut Ui, label: &str, desc: &str, on: bool) -> Id {
        if ui.theme.row_icons || !self.stacked {
            // icon (Halo), words, then the switch on the right like every other control (Windows 11 rows)
            let r = self.row(ui, label, desc);
            let id = ui.add(r, Kind::Switch { on, label: String::new(), knob: Anim::new(if on { 1.0 } else { 0.0 }) }, Style::leaf());
            ui.set_name(id, label, desc);
            return id;
        }
        let h = self.row_holder(ui);
        let pad = if ui.theme.select_inverse { 10.0 } else { 4.0 };
        let r = ui.add(h, Kind::Spacer, Style::col().w(Size::Fill(1.0)).gap(2.0).pad(0.0, pad, 0.0, pad));
        // 2.0.0 (final check): a label too long for one line here (a small window, or Russian) is a label of its own
        // beside the switch, on as many lines as it needs (it ended in "..."; `--set-fit-old` = before)
        let st = ui.theme.body;
        let long = self.fits() && ui.text.layout(label, st, f32::INFINITY).w + ui.theme.switch_w + 12.0 > self.narrow_w(ui);
        let id = if long {
            let sr = ui.add(r, Kind::Spacer, Style::row().w(Size::Fill(1.0)).gap(12.0).align(Align::Start));
            let id = ui.add(sr, Kind::Switch { on, label: String::new(), knob: Anim::new(if on { 1.0 } else { 0.0 }) }, Style::leaf());
            let l = ui.add(sr, Kind::Label { text: label.into(), role: TextRole::Body, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
            self.mark(ui, l, label);
            ui.set_name(id, label, desc);
            id
        } else {
            let id = ui.add(r, Kind::Switch { on, label: label.into(), knob: Anim::new(if on { 1.0 } else { 0.0 }) }, Style::leaf().w(Size::Fill(1.0)));
            self.mark(ui, id, label);
            id
        };
        if !desc.is_empty() {
            let indent = ui.theme.switch_w + 12.0;
            let dr = ui.add(r, Kind::Spacer, Style::row().w(Size::Fill(1.0)));
            ui.add(dr, Kind::Spacer, Style::leaf().w(Size::Px(indent)));
            let dc = ui.add(dr, Kind::Spacer, Style::col().w(Size::Fill(1.0)).gap(2.0));
            self.desc(ui, dc, label, desc);
        }
        let indent = ui.theme.switch_w + 12.0;
        self.add_tag(ui, r, indent);
        id
    }
    fn dd(&mut self, ui: &mut Ui, page: Page, label: &str, desc: &str, words: &str, opts: &[&str], sel: usize, k: SetKey) {
        if !self.on(ui, page, label, desc, words) {
            return;
        }
        let id = self.dd_raw(ui, label, desc, opts, sel);
        self.map.push((id, k));
    }
    fn dd_raw(&mut self, ui: &mut Ui, label: &str, desc: &str, opts: &[&str], sel: usize) -> Id {
        let r = self.row(ui, label, desc);
        let id = ui.add(r, Kind::Dropdown { options: opts.iter().map(|s| s.to_string()).collect(), sel }, Style::leaf());
        // as wide as its longest choice, 220 to 280 (a longer one ends in "…")
        let (w, _) = ui.measure(id, f32::INFINITY, f32::INFINITY);
        ui.nm(id).style.w = Size::Px(w.clamp(220.0, 280.0));
        self.fit(ui, r, id);
        ui.set_name(id, label, desc);
        id
    }
    /// A control so wide it would squeeze its row's words goes under them (in the words' column), left-aligned.
    /// Stacked Settings already puts every control under its words.
    fn fit(&mut self, ui: &mut Ui, r: Id, id: Id) {
        if self.stacked || self.row_w <= 0.0 {
            return;
        }
        let w = match ui.n(id).style.w {
            Size::Px(px) => px,
            _ => ui.measure(id, f32::INFINITY, f32::INFINITY).0,
        };
        if self.row_w - w >= WORDS_MIN {
            return;
        }
        // the words' column is the row's child just before the control
        let kids = ui.n(r).children.clone();
        let Some(pos) = kids.iter().position(|&k| k == id) else { return };
        if pos == 0 {
            return;
        }
        let col = kids[pos - 1];
        ui.nm(r).children.retain(|&k| k != id);
        ui.nm(col).children.push(id);
        ui.nm(id).parent = Some(col);
        ui.nm(col).style.align = Align::Start;
        ui.nm(col).style.gap = 6.0;
        ui.layout_dirty = true;
    }
    /// A row of buttons wider than a narrow page: one under the other (they ran out of the page's right edge).
    fn stack_if_wide(&self, ui: &mut Ui, row: Id) {
        if self.stacked && self.fits() && ui.measure(row, f32::INFINITY, f32::INFINITY).0 > self.narrow_w(ui) {
            let st = &mut ui.nm(row).style;
            st.dir = crate::ui::Dir::Col;
            st.align = Align::Start;
            st.gap = 6.0;
        }
    }
    /// `--set-fit-old`: Settings rows as before 2.0.0's final check.
    fn fits(&self) -> bool {
        !crate::util::flag("--set-fit-old")
    }
    /// The room a control or a line of words has in a stacked (narrow) Settings row: the window less the page's
    /// sides (24 each) and the card's (16 each), and less a hair.
    fn narrow_w(&self, ui: &Ui) -> f32 {
        if self.stacked { ui.w - 48.0 - 32.0 - 16.0 } else { self.row_w }
    }
    /// A few choices side by side; as a drop-down when they don't fit the row whole (2.0.0 final check: in a small
    /// window "Only when paused" ended in "...", and Russian lost more). Both report a choice the same way.
    fn seg_or_dd(&mut self, ui: &mut Ui, r: Id, opts: &[&str], sel: usize) -> Id {
        let id = ui.add(r, Kind::Segmented { options: opts.iter().map(|s| s.to_string()).collect(), sel, sel_x: Anim::new(sel as f32) }, Style::leaf());
        if !self.fits() || !self.stacked || ui.measure(id, f32::INFINITY, f32::INFINITY).0 <= self.narrow_w(ui) {
            return id;
        }
        ui.remove(id);
        let id = ui.add(r, Kind::Dropdown { options: opts.iter().map(|s| s.to_string()).collect(), sel }, Style::leaf());
        let (w, _) = ui.measure(id, f32::INFINITY, f32::INFINITY);
        let room = self.narrow_w(ui);
        ui.nm(id).style.w = Size::Px(w.max(220.0).min(room));
        id
    }
    fn seg_act(&mut self, ui: &mut Ui, label: &str, desc: &str, opts: &[&str], sel: usize, a: SetAct) -> Id {
        let r = self.row(ui, label, desc);
        let id = self.seg_or_dd(ui, r, opts, sel);
        self.fit(ui, r, id);
        ui.set_name(id, label, desc);
        self.extra.push((id, a));
        id
    }
    fn dd_act(&mut self, ui: &mut Ui, label: &str, desc: &str, opts: &[&str], sel: usize, a: SetAct) -> Id {
        let id = self.dd_raw(ui, label, desc, opts, sel);
        self.extra.push((id, a));
        id
    }
    fn button(&mut self, ui: &mut Ui, parent: Id, label: &str, icon: Option<char>, tip: &str, look: BtnLook, a: SetAct) -> Id {
        let b = ui.add(parent, Kind::Button { label: label.into(), icon, look, toggle: None, on: Anim::new(0.0) }, Style::leaf().h(Size::Px(32.0)));
        ui.set_name(b, if label.is_empty() { tip } else { label }, tip);
        self.extra.push((b, a));
        b
    }
}

const FONT_CHOICES: [&str; 11] = ["Default", "Inter", "Segoe UI", "Segoe UI Variable Text", "Bahnschrift", "Calibri", "Verdana", "Georgia", "Trebuchet MS", "Consolas", "Comic Sans MS"];
const WEIGHTS: [&str; 5] = ["Default", "Light", "Normal", "SemiBold", "Bold"];
const SPEEDS_M: [(&str, &str); 8] = [("Default", ""), ("Fastest", "0.4"), ("Extra fast", "0.55"), ("Fast", "0.7"), ("Normal", "1"), ("Slow", "1.4"), ("Extra slow", "2"), ("Super slow", "3")];
/// 16 ready colours in the picker (neutral first, then a few quiet tints).
const READY: [u32; 16] = [0x000000, 0x121212, 0x1E1E1E, 0x2B2B2B, 0x4A4A4A, 0x8A8A8A, 0xD6D6D6, 0xFFFFFF, 0x0A84FF, 0x30A46C, 0xE5A50A, 0xE5484D, 0x8E4EC6, 0x0B7285, 0xC2410C, 0xF2F2F2];

/// How often Settings was rebuilt (tests: About rebuilt itself without end, 12 Dec: see `rebuild_settings`).
pub static SETTINGS_BUILDS: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);

impl Viewer {
    /// The window crossed a width where Settings is built differently (stacked rows, the icon rail).
    pub(super) fn settings_layout_changed(&self, w: f32) -> bool {
        Self::settings_stacked(w) != self.settings_was_stacked || (Self::settings_rail(w) && Self::settings_icon_rail(w)) != self.set.icon_rail
    }
    pub(super) fn settings_stacked(window_w: f32) -> bool {
        window_w < 640.0
    }
    /// The rail is shown when the window is wide enough; else a page drop-down sits at the top.
    fn settings_rail(window_w: f32) -> bool {
        window_w >= 640.0
    }
    /// Between 640 and 820 the rail shows only its icons (the names show when pointed at).
    fn settings_icon_rail(window_w: f32) -> bool {
        window_w < 820.0
    }

    fn snap(&self) -> Snap {
        Snap { look: self.s.look.clone(), mode: self.s.look_mode, custom: CustomLook::from_settings(&self.s) }
    }
    fn restore(&mut self, sn: &Snap) {
        self.s.look = sn.look.clone();
        self.s.look_mode = sn.mode;
        match &sn.custom {
            Some(cl) => cl.to_settings(&mut self.s),
            None => {
                self.s.remove_prefix("custom.");
                self.s.remove_line("customBase");
                self.s.remove_line("customName");
            }
        }
    }
    /// Remembers the look before a change (undo); a new change forgets what was undone.
    fn push_undo(&mut self, sn: Snap) {
        if self.set.undo.last() != Some(&sn) {
            self.set.undo.push(sn);
            if self.set.undo.len() > 200 {
                self.set.undo.remove(0);
            }
        }
        self.set.redo.clear();
        // (the notice's Undo is for the look it names, not for this newer change: it goes: second code review, P10)
        if let Some(n) = self.set.notice.as_mut() {
            n.2 = 0.0;
        }
    }

    /// Tests: the box round Settings' content (x,y,w,h), without the strip that moves the window.
    pub fn t_settings_box(&self, ui: &mut Ui) -> String {
        if ui.layout_dirty {
            ui.layout();
        }
        let Some((page, ..)) = self.settings_page.as_ref().filter(|p| ui.alive(p.0)) else { return "-".into() };
        let kids: Vec<_> = ui.n(*page).children.iter().map(|&k| ui.n(k)).filter(|n| n.style.abs.is_none()).map(|n| n.rect).collect();
        let b = kids.iter().skip(1).fold(kids[0], |a, r| a.union(r));
        format!("{:.0},{:.0},{:.0},{:.0}", b.x, b.y, b.w, b.h)
    }

    /// Settings on its own panel (clear glass) is at most this high, header and all: what a bigger window has more stays
    /// free, half above and half below it. The same on every page, so nothing jumps from page to page.
    fn settings_free(ui: &Ui, panel: bool) -> f32 {
        if !panel || crate::util::flag("--set-panel-old") {
            return 0.0;
        }
        ((ui.h - (ui.menu_top + 10.0).max(60.0) - 18.0 - 780.0) / 2.0).max(0.0).round()
    }

    /// The window got another size: the panel's room above and below follows.
    pub(super) fn settings_place(&mut self, ui: &mut Ui) {
        let Some((page, ..)) = self.settings_page.clone().filter(|p| ui.alive(p.0)) else { return };
        let panel = matches!(ui.n(page).kind, Kind::Panel { fill: Fill::Veil, .. });
        if !panel {
            return;
        }
        let free = Self::settings_free(ui, true);
        let preview = self.set.cur == Page::Buttons && self.set.query.is_empty() && self.welcome.is_none();
        let low = if preview { self.strip_bottom(ui) + if self.s.strip { 72.0 } else { 6.0 } } else { 18.0 };
        let (top, low) = ((ui.menu_top + 10.0).max(60.0) + free, low.max(18.0 + free));
        let was = ui.n(page).style.pad;
        if (was[1], was[3]) == (top, low) {
            return;
        }
        ui.nm(page).style.pad = [was[0], top, was[2], low];
        // (the strip that moves the window reaches up to the window's top)
        let grip = ui.n(page).children.iter().copied().find(|&k| ui.n(k).drag && ui.n(k).style.abs.is_some());
        if let Some(g) = grip {
            let st = &mut ui.nm(g).style;
            st.h = Size::Px(top + 46.0);
            if let Some(a) = st.abs.as_mut() {
                a.y = -top;
            }
        }
        // the list of pages: as high as its rows, or what there is
        let nav = self.set.extra.iter().find(|e| e.1 == SetAct::Nav).map(|e| e.0).filter(|&n| ui.alive(n));
        if let Some(nav) = nav {
            let rh = ui.theme.rail_h;
            ui.nm(nav).style.h = Size::Px((rh * Page::ALL.len() as f32).min((ui.h - top - 62.0 - low - 18.0).max(rh * 3.0)));
        }
        ui.layout_dirty = true;
    }

    pub(super) fn open_settings(&mut self, ui: &mut Ui) {
        if self.settings_page.is_some() {
            return;
        }
        // fresh stats once per opening: a rebuild keeps "asked" (fresh stats rebuild the About page, and the rebuilt
        // page asked again: it rebuilt itself ~1500 times a second and a click met a page not laid out yet, so
        // nothing on it took a click: the user, 12 Dec)
        if !self.set.rebuilding {
            self.set.stats_asked = false;
        }
        let root = ui.root;
        // Clear glass: a veil over the live picture or video; else the frosted / sharp picture under a dark layer
        let fill = if ui.theme.glass == Glass::Clear { Fill::Veil } else { Fill::Backdrop };
        // (Settings is not "open" yet while it is being built: the page and the search say whether the bars will show)
        let preview = self.set.cur == Page::Buttons && self.set.query.is_empty() && self.welcome.is_none();
        let low = if preview { self.strip_bottom(ui) + if self.s.strip { 72.0 } else { 6.0 } } else { 18.0 };
        let free = Self::settings_free(ui, fill == Fill::Veil);
        let low = low.max(18.0 + free);
        let page = ui.add(root, Kind::Panel { fill, radius: 0.0, edge: false, shadow: false }, Style::col().align(Align::Center).pad(24.0, (ui.menu_top + 10.0).max(60.0) + free, 24.0, low).abs_edges(Align::Stretch, Align::Stretch, 0.0, 0.0, 0.0, 0.0));
        ui.set_name(page, fvlang::t("set.title"), "");
        // under the window's top bar (name, minimize, maximize, close stay usable while Settings is open)
        {
            let top = self.ch.top;
            let kids = &mut ui.nm(root).children;
            if let Some(pos) = kids.iter().position(|&k| k == page) {
                kids.remove(pos);
                let at = kids.iter().position(|&k| k == top).unwrap_or(kids.len());
                kids.insert(at, page);
            }
        }
        ui.make_layer(page, 0.0);
        let rail = Self::settings_rail(ui.w);
        self.set.icon_rail = false;
        // wide windows: a wider column (up to 1120) so the page doesn't sit in a narrow strip
        let max_w = if rail { (ui.w * 0.7).clamp(920.0, 1120.0) } else { 640.0 };
        // Settings lies over the window's drag strip: its own top (the space above the header and the header's empty
        // parts, the title included) drags the window (5 Dec report: with Settings open the window couldn't be moved)
        let top_pad = (ui.menu_top + 10.0).max(60.0) + free;
        let grip = ui.add(page, Kind::Panel { fill: Fill::None, radius: 0.0, edge: false, shadow: false }, Style::leaf().h(Size::Px(top_pad + 46.0)).abs_edges(Align::Stretch, Align::Start, -24.0, -top_pad, -24.0, 0.0));
        ui.nm(grip).drag = true;
        // the header (title, search, Done) stays put; only the page below it scrolls
        let header = ui.add(page, Kind::Spacer, Style::row().w(Size::Fill(1.0)).max_w(max_w).align(Align::Center).gap(12.0).pad(0.0, 0.0, 12.0, 12.0));
        ui.nm(header).drag = true;
        // (a title too wide for a narrow window beside Done, Ink's big one in Russian: the smaller heading)
        let st = crate::ui::role_style(&ui.theme, TextRole::Title);
        let big = ui.text.layout(fvlang::t("set.title"), st, f32::INFINITY).w > ui.w - 48.0 - 12.0 - 150.0 && !crate::util::flag("--set-fit-old");
        Self::label(ui, header, fvlang::t("set.title"), if big { TextRole::Subtitle } else { TextRole::Title });
        Self::spacer(ui, header);
        let mut tb = crate::textbox::TextBox::new(fvlang::t("set.search"));
        tb.text = self.set.query.clone();
        tb.caret = tb.text.len();
        tb.anchor = tb.caret;
        tb.icon = Some('\u{E721}');
        tb.clear = true;
        // narrow windows: the search box gets its own full-width row under the title and Done (Ink's 48 px title
        // left no room for all three)
        let narrow = Self::settings_stacked(ui.w);
        let mut tbo = Some(tb);
        let search = if narrow { None } else { Some(ui.add(header, Kind::TextBox(Box::new(tbo.take().unwrap())), Style::leaf().w(Size::Px(220.0)).h(Size::Px(34.0)))) };
        let done = ui.add(header, Kind::Button { label: fvlang::t("btn.done").into(), icon: None, look: BtnLook::Accent, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(96.0)).h(Size::Px(34.0)));
        ui.set_name(done, fvlang::t("btn.done"), fvlang::t("set.doneTip"));
        let search = search.unwrap_or_else(|| {
            let row = ui.add(page, Kind::Spacer, Style::row().w(Size::Fill(1.0)).max_w(max_w).pad(0.0, 0.0, 0.0, 12.0));
            ui.add(row, Kind::TextBox(Box::new(tbo.take().unwrap())), Style::leaf().w(Size::Fill(1.0)).h(Size::Px(34.0)))
        });
        ui.set_name(search, fvlang::t("set.search"), fvlang::t("set.searchTip"));
        self.set.search = Some(search);
        let body = ui.add(page, Kind::Spacer, Style::row().w(Size::Fill(1.0)).max_w(max_w).h(Size::Fill(1.0)).gap(24.0).align(Align::Start));
        let mut extra: Vec<(Id, SetAct)> = vec![(search, SetAct::Search)];
        if rail {
            let names: Vec<String> = Page::ALL.iter().map(|p| p.name().to_string()).collect();
            let icons: Vec<char> = Page::ALL.iter().map(|p| p.icon()).collect();
            let rh = ui.theme.rail_h;
            let sel = if self.set.query.is_empty() { Page::ALL.iter().position(|p| *p == self.set.cur) } else { None };
            let icon_rail = Self::settings_icon_rail(ui.w);
            self.set.icon_rail = icon_rail;
            let holder = match ui.theme.layout {
                // Halo: a floating glass card (DIRECTION §3); Liquid Glass the same, lighter
                crate::theme::Layout::Islands => ui.add(body, Kind::Panel { fill: Fill::Glass, radius: if icon_rail { 24.0 } else { 26.0 }, edge: true, shadow: false }, Style::col().w(Size::Px(if icon_rail { 64.0 } else { 232.0 })).pad_all(8.0)),
                _ => ui.add(body, Kind::Spacer, Style::col().w(Size::Px(if icon_rail { 52.0 } else { 220.0 }))),
            };
            // (as tall as its rows, or what the window leaves: it scrolls then)
            let room = (ui.h - (ui.menu_top + 10.0).max(60.0) - free - 62.0 - low - 18.0).max(rh * 3.0);
            let nav = ui.add(holder, Kind::List { items: names, icons, row: rh, rail: true, sel, hot: None, sel_y: Anim::new(sel.unwrap_or(0) as f32 * rh), hot_y: Anim::new(0.0), scroll: Scroller::new() }, Style::leaf().w(Size::Fill(1.0)).h(Size::Px((rh * Page::ALL.len() as f32).min(room))));
            ui.set_name(nav, fvlang::t("set.pagesName"), "");
            extra.push((nav, SetAct::Nav));
        }
        let sc = ui.add(body, Kind::Scroll(Scroller::new()), Style::col().w(Size::Fill(1.0)).h(Size::Fill(1.0)).gap(10.0).pad(0.0, 0.0, 12.0, 24.0));
        ui.set_name(sc, fvlang::t("set.listName"), "");
        self.settings_scroll = Some(sc);
        let stacked = Self::settings_stacked(ui.w);
        self.settings_was_stacked = stacked;
        let q: Vec<String> = self.set.query.to_lowercase().split_whitespace().map(|s| s.to_string()).collect();
        // (the page column: the window less its sides, at most max_w, less the rail and its gap, the scroll's right
        // padding and a row's own paddings, icon and gap: 650 at a 1000-wide window, as measured in a shot)
        let rail_w = if rail { (if Self::settings_icon_rail(ui.w) { 64.0 } else { 232.0 }) + 24.0 } else { 0.0 };
        let row_w = (ui.w - 80.0).min(max_w) - rail_w - 24.0 - 20.0 - if ui.theme.row_icons && (self.set.cur == Page::Keyboard || crate::util::flag("--set-cards-old")) { 36.0 } else { 0.0 } - 16.0;
        let mut b = B { sc, stacked, q, page: self.set.cur, last: None, found: 0, map: Vec::new(), extra, rows: 0, card: 0, gap: false, tag: None, more_open: self.set.more_open.clone(), more_rows: Vec::new(), row_w };
        if !rail && b.q.is_empty() {
            let names: Vec<&str> = Page::ALL.iter().map(|p| p.name()).collect();
            let i = Page::ALL.iter().position(|p| *p == self.set.cur).unwrap_or(0);
            let id = ui.add(sc, Kind::Dropdown { options: names.iter().map(|s| s.to_string()).collect(), sel: i }, Style::leaf().w(Size::Px(240.0)));
            ui.set_name(id, fvlang::t("part.page"), "");
            b.extra.push((id, SetAct::PageDrop));
        }
        if b.q.is_empty() && rail {
            Self::label(ui, sc, self.set.cur.name(), TextRole::Subtitle);
        }
        self.set.rows.clear();
        self.set.swatches.clear();
        self.set.preview = None;
        // searching: how many settings match, over the results
        let count = (!b.q.is_empty()).then(|| ui.add(sc, Kind::Label { text: String::new(), role: TextRole::Secondary, wrap: false }, Style::leaf().pad(0.0, 0.0, 0.0, 2.0)));
        self.set.addon_rows.clear();
        self.settings_rows(ui, &mut b);
        if let Some(cl) = count {
            if b.found > 0 {
                if let Kind::Label { text, .. } = &mut ui.nm(cl).kind {
                    *text = fvlang::tn("set.found", b.found as i64, &[]);
                }
            } else {
                ui.remove(cl);
                // nothing found: a quiet empty state in the middle of the list, with words to try
                let e = ui.add(sc, Kind::Spacer, Style::col().w(Size::Fill(1.0)).align(Align::Center).gap(8.0).pad(0.0, 56.0, 0.0, 0.0));
                ui.add(e, Kind::Label { text: "\u{E721}".into(), role: TextRole::BigIcon, wrap: false }, Style::leaf());
                ui.add(e, Kind::Spacer, Style::leaf().h(Size::Px(4.0)));
                let shown: String = self.set.query.trim().chars().take(40).collect();
                ui.add(e, Kind::Label { text: fvlang::tf("set.noMatch", &[("shown", &shown.to_string())]), role: TextRole::Subtitle, wrap: true }, Style::leaf().max_w(460.0));
                ui.add(e, Kind::Label { text: fvlang::t("set.tryOther").into(), role: TextRole::Secondary, wrap: true }, Style::leaf());
                // chips in rows that fit the list (a narrow window gets two rows, never a chip cut off)
                let per = if b.stacked { 3 } else { SUGGEST.len() };
                let mut chips = e;
                for (i, w) in SUGGEST.iter().enumerate() {
                    if i % per == 0 {
                        chips = ui.add(e, Kind::Spacer, Style::row().gap(8.0).pad(0.0, if i == 0 { 8.0 } else { 0.0 }, 0.0, 0.0));
                    }
                    let ch = ui.add(chips, Kind::Button { label: (*w).into(), icon: None, look: BtnLook::Standard, toggle: None, on: Anim::new(0.0) }, Style::leaf().h(Size::Px(32.0)));
                    ui.set_name(ch, &fvlang::tf("set.searchFor", &[("w", &w.to_string())]), "");
                    b.extra.push((ch, SetAct::Suggest(i as u8)));
                }
            }
        }
        let mo = ui.theme.motion.clone();
        let l = ui.layer(page);
        l.opacity.set(0.0);
        l.opacity.to_comp(1.0, mo.ms(mo.normal), Curve::Out3);
        ui.set_focus(Some(done));
        self.set.extra = b.extra;
        self.set.more_rows = b.more_rows;
        self.settings_page = Some((page, done, b.map));
        ui.glass_page = Some(page);
        ui.toasts_low = true;
        // the photo controls step aside while Settings is open (they sat over its text)
        self.toggle_info(ui, false);
        self.sync_hidden(ui);
        self.settings_blur(ui);
    }

    /// Every settings row (B::on decides which are on screen).
    fn settings_rows(&mut self, ui: &mut Ui, b: &mut B) {
        let s = self.s.clone();
        let t = ui.theme.clone();
        use Page as P;
        // ---------------------------------------------------------------- Appearance
        if b.on(ui, P::Appearance, fvlang::t("set.look"), fvlang::t("set.look.desc"), "theme skin style colours colors design halo ink liquid glass photos clean midnight neutral custom") {
            self.look_cards(ui, b);
        }
        if t.dark || LookId::parse(&s.look).has_light() || CustomLook::from_settings(&s).map(|c| c.base.has_light()).unwrap_or(false) {
            let cur_light = match s.look.as_str() {
                "Custom" => CustomLook::from_settings(&s).map(|c| c.base.has_light()).unwrap_or(false),
                l => LookId::parse(l).has_light(),
            };
            if cur_light {
                b.seg(ui, P::Appearance, fvlang::t("set.darkLight"), "", "dark mode light mode night bright white black theme like windows system", &[fvlang::t("set.darkLight.o0"), fvlang::t("set.darkLight.o1"), fvlang::t("set.darkLight.o2")], s.look_mode.min(2) as usize, SetKey::LookMode);
            }
        }
        // the app's language (4d): the change shows at once
        {
            let opts = fvlang::choices();
            let opts: Vec<&str> = opts.iter().map(|o| o.as_str()).collect();
            let words = fvlang::search_words("set.language.words");
            b.dd(ui, P::Appearance, fvlang::t("set.language"), "", &words, &opts, fvlang::Choice::parse(&s.language).index(), SetKey::Language);
        }
        b.gap();
        // settings that only change something in one look are shown only in that look
        if t.glows {
            b.seg(ui, P::Appearance, fvlang::t("set.glow"), "", "glow light shine halo", &[fvlang::t("set.glow.o0"), fvlang::t("set.glow.o1"), fvlang::t("set.glow.o2")], s.glow as usize, SetKey::Glow);
        }
        // one Glass slider for every look, from fully clear to fully frosted (the user, 1 Dec 2026, like iPhone's
        // Liquid Glass setting). It changes the picture behind the bars, menus and Settings live while it is dragged;
        // the old Clear / Frosted are its two ends.
        if b.on(ui, P::Appearance, fvlang::t("set.glass"), "", "glass frosted clear transparent see-through blur liquid") {
            let r = b.row(ui, fvlang::t("set.glass"), fvlang::t("set.glass.desc"));
            let v = (s.glass * 100.0).round();
            // (5 Dec 2026, the user: Settings covered the bars, so dragging looked like it did nothing) the slider
            // sits in a holder that becomes a floating glass pill while it is dragged; Settings then steps back and
            // the real bars and picture show the glass as it changes (`glass_preview`)
            let holder = ui.add(r, Kind::Panel { fill: Fill::None, radius: 22.0, edge: false, shadow: false }, Style::row().pad(10.0, 6.0, 10.0, 6.0).align(Align::Center));
            self.set.glass_holder = Some(holder);
            let sl = ui.add(holder, Kind::Slider { value: v, min: 0.0, max: 100.0, step: 0.0, shown: Anim::new(v), drag: false, thumb: Anim::new(0.0) }, Style::leaf().w(Size::Px(200.0)));
            ui.set_name(sl, fvlang::t("set.glass"), fvlang::t("set.glass.ends"));
            b.extra.push((sl, SetAct::Glass));
        }
        // looks with see-through bars (today: Custom looks; the built-in ones have their own shades or solid bars)
        if t.see_through_bars() && t.look == LookId::Custom && b.on(ui, P::Appearance, fvlang::tr(SHADE.0), fvlang::tr(SHADE.1), SHADE.2) {
            b.sw_act(ui, fvlang::tr(SHADE.0), fvlang::tr(SHADE.1), t.bar_shade, SetAct::EdShade);
        }
        if t.layout == crate::theme::Layout::Ink {
            b.seg(ui, P::Appearance, fvlang::t("set.counter"), "", "counter number time clock corner", &[fvlang::t("set.counter.o0"), fvlang::t("set.counter.o1"), fvlang::t("set.counter.o2")], s.counter as usize, SetKey::Counter);
            b.seg(ui, P::Appearance, fvlang::t("set.edgeLine"), fvlang::t("set.edgeLine.desc"), "progress line bar edge position", &[fvlang::t("set.edgeLine.o0"), fvlang::t("set.edgeLine.o1"), fvlang::t("set.glow.o0")], s.edge_line as usize, SetKey::EdgeLine);
            b.sw(ui, P::Appearance, fvlang::t("set.shade"), fvlang::t("set.shade.desc"), "shade shadow vignette dim dark darken gradient scrim controls buttons", s.shade, SetKey::Shade);
        }
        b.gap();
        let mi = ["Auto", "Full", "Reduced", "Off"].iter().position(|m| *m == s.animations || (*m == "Full" && s.animations == "On")).unwrap_or(0);
        b.seg(ui, P::Appearance, fvlang::t("set.motion"), fvlang::t("set.motion.desc"), "motion movement transitions effects reduce", &[fvlang::t("set.motion.o0"), fvlang::t("set.glow.o2"), fvlang::t("set.motion.o2"), fvlang::t("set.glow.o0")], mi, SetKey::Motion);
        b.sw(ui, P::Appearance, fvlang::t("set.openFade"), fvlang::t("set.openFadeDesc"), "open window fade appear", s.open_fade, SetKey::OpenFade);
        // ---------------------------------------------------------------- Custom look
        self.custom_rows(ui, b);
        // ---------------------------------------------------------------- Viewing
        b.dd(ui, P::Viewing, fvlang::t("set.order"), "", "sort order files name date modified explorer", &[fvlang::t("set.order.o0"), fvlang::t("set.order.o1"), fvlang::t("set.order.o2"), fvlang::t("set.order.o3")], s.order as usize, SetKey::Order);
        b.dd(ui, P::Viewing, fvlang::t("set.show"), "", "filter only photos videos music files types", &[fvlang::t("set.show.o0"), fvlang::t("set.show.o1"), fvlang::t("set.show.o2"), fvlang::t("set.show.o3"), fvlang::t("set.show.o4")], s.show as usize, SetKey::Show);
        b.sw(ui, P::Viewing, fvlang::t("set.wrap"), "", "wrap around loop folder first last", s.wrap, SetKey::Wrap);
        // (1.x: photos every 2 / 4 / 8 s; until 30 Nov 2026 the speed could only be set in the settings file)
        let slide = match s.slide_seconds { 0..=2 => 0, 3..=5 => 1, _ => 2 };
        b.seg(ui, P::Viewing, fvlang::t("set.slideSpeed"), fvlang::t("set.slideSpeed.desc"), "slideshow slide show seconds speed photos", &[fvlang::t("set.secs2"), fvlang::t("set.secs4"), fvlang::t("set.secs8")], slide, SetKey::SlideSeconds);
        b.gap();
        b.sw(ui, P::Viewing, fvlang::t("set.strip"), fvlang::t("set.strip.desc"), "strip thumbnails filmstrip band small pictures neighbours", s.strip, SetKey::Strip);
        b.sw(ui, P::Viewing, fvlang::t("set.actualSize"), "", "zoom 100% small pictures fit", s.actual_size, SetKey::ActualSize);
        b.sw(ui, P::Viewing, fvlang::t("set.crossfade"), fvlang::t("set.crossfade.desc"), &fvlang::search_words("set.crossfade.words"), s.crossfade, SetKey::Crossfade);
        let hd = if s.hide_delay <= 0.0 { 3 } else if s.hide_delay < 2.0 { 0 } else if s.hide_delay < 4.0 { 1 } else { 2 };
        b.dd(ui, P::Viewing, fvlang::t("set.hideAfter"), fvlang::t("set.hideAfter.desc"), "bars buttons fade disappear hide timeout", &[fvlang::t("set.hide15"), fvlang::t("set.hide25"), fvlang::t("set.hide5"), fvlang::t("set.hideAfter.never")], hd, SetKey::HideDelay);
        b.sw(ui, P::Viewing, fvlang::t("set.keepOnTop"), "", &fvlang::search_words("set.keepOnTop.words"), s.pinned, SetKey::Pinned);
        b.gap();
        let left = s.line("rotateLeft") == Some("1");
        b.seg(ui, P::Viewing, fvlang::t("set.rotateTurns"), fvlang::t("set.rotateTurns.desc"), &fvlang::search_words("set.rotateTurns.words"), &[fvlang::t("set.rotateTurns.o0"), fvlang::t("set.rotateTurns.o1")], left as usize, SetKey::RotateLeft);
        b.sw(ui, P::Viewing, fvlang::t("set.saveTurns"), fvlang::t("set.saveTurns.desc"), "rotate rotation turn save exif", s.save_rotation, SetKey::SaveRotation);
        b.sw(ui, P::Viewing, fvlang::t("set.confirmDelete"), "", "delete confirm recycle bin trash", s.confirm_delete, SetKey::ConfirmDelete);
        // ---------------------------------------------------------------- Videos and songs
        b.sw(ui, P::Videos, fvlang::t("set.autoplay"), "", "autoplay start automatically play", s.autoplay, SetKey::Autoplay);
        b.sw(ui, P::Videos, fvlang::t("set.repeat"), "", "loop replay again repeat", s.repeat, SetKey::RepeatVideos);
        b.seg(ui, P::Videos, fvlang::t("set.atEnd"), "", "end next stop autoplay", &[fvlang::t("set.atEnd.o0"), fvlang::t("set.atEnd.o1")], s.play_next as usize, SetKey::AtEnd);
        b.sw(ui, P::Videos, fvlang::t("set.resume"), fvlang::t("set.resume.desc"), "resume remember position", s.resume, SetKey::Resume);
        b.gap();
        b.sw(ui, P::Videos, fvlang::t("set.evenVolume"), "", "loudness normalize normalise audio sound level quiet loud", s.even_volume, SetKey::EvenVolume);
        b.sw(ui, P::Videos, fvlang::t("menu.samePitch"), fvlang::t("set.samePitch.desc"), "pitch speed tempo chipmunk voice", s.keep_pitch, SetKey::SamePitch);
        let skips = ["5", "10", "15", "30", "60"];
        let si = |v: u32| skips.iter().position(|x| x.parse::<u32>().ok() == Some(v)).unwrap_or(1);
        b.seg(ui, P::Videos, fvlang::t("set.skipBack"), "", "skip jump back rewind seconds", &skips, si(s.skip_back), SetKey::SkipBackLen);
        b.seg(ui, P::Videos, fvlang::t("set.skipForward"), "", "skip jump forward seconds", &skips, si(s.skip_forward), SetKey::SkipFwdLen);
        b.gap();
        b.seg(ui, P::Videos, fvlang::t("set.centerPlay"), "", "play pause button middle centre center big", &[fvlang::t("set.show"), fvlang::t("set.centerPlay.o1"), fvlang::t("set.centerPlay.o2")], s.center_play as usize, SetKey::CenterPlay);
        b.sw(ui, P::Videos, fvlang::t("set.dim"), "", "dim darken scrim shade controls", s.dim, SetKey::Dim);
        b.sw(ui, P::Videos, fvlang::t("set.fadePaused"), "", "hide fade controls paused pause bars", s.fade_paused, SetKey::FadePaused);
        b.sw(ui, P::Videos, fvlang::t("set.miniVolume"), fvlang::t("set.miniVolume.desc"), "mini player volume speaker mute", s.mini_volume, SetKey::MiniVolume);
        // subtitles (1.x's AddSubtitleSettings, AddTranslateSettings' last row)
        b.heading(ui, P::Videos, fvlang::t("cap.subtitles"));
        let subs_on = s.line("subs").map(|v| v == "1").unwrap_or(true);
        b.sw(ui, P::Videos, fvlang::t("cap.show"), fvlang::t("set.subsDesc"), "subtitles captions cc srt vtt show", subs_on, SetKey::Subs);
        let sub_size = s.line("subSize").and_then(|v| v.parse::<usize>().ok()).unwrap_or(1).min(2);
        b.dd(ui, P::Videos, fvlang::t("row.subSize"), "", "subtitles captions size font big small large", &[fvlang::t("set.counter.o1"), fvlang::t("grid.medium"), fvlang::t("grid.large")], sub_size, SetKey::SubSize);
        b.gap();
        self.addon_row(ui, b, fvcaptions::AddonId::Whisper, "Automatic captions", fvlang::t("set.autoCapsDesc"), "automatic captions whisper speech transcribe download add-on");
        self.addon_row(ui, b, fvcaptions::AddonId::WhisperLarge, "Better quality captions", fvlang::t("set.betterCapsDesc"), "better quality large whisper model captions download add-on");
        self.addon_row(ui, b, fvcaptions::AddonId::Parakeet, "Faster captions (Parakeet)", fvlang::t("set.fasterCapsDesc"), "faster captions parakeet nvidia speech download add-on");
        let eng = s.line("captionEngine").and_then(|v| v.parse::<usize>().ok()).unwrap_or(0).min(2);
        b.dd(ui, P::Videos, fvlang::t("row.capEngine"), fvlang::t("set.engineDesc"), "caption engine parakeet whisper automatic", &[fvlang::t("set.engineAuto"), "Parakeet", "Whisper"], eng, SetKey::CapEngine);
        let lang = s.line("captionLang").and_then(|v| fvcaptions::whisper::LANGUAGE_CODES.iter().position(|c| *c == v)).unwrap_or(0);
        b.dd(ui, P::Videos, fvlang::t("row.spoken"), fvlang::t("set.spokenDesc"), "language spoken captions whisper auto detect", &fvcaptions::whisper::LANGUAGE_NAMES, lang, SetKey::CapLang);
        b.gap();
        self.addon_row(ui, b, fvcaptions::AddonId::Translate, "English translation", fvlang::t("set.translateDesc"), "english translation translate hy-mt2 llama download add-on");
        let (so, se) = (s.line("subsOrig").map(|v| v != "0").unwrap_or(true), s.line("subsEn").map(|v| v != "0").unwrap_or(true));
        let two = if so && se { 0 } else if so { 1 } else { 2 };
        b.dd(ui, P::Videos, fvlang::t("row.twoLangs"), fvlang::t("set.twoLangsDesc"), "subtitles english translation two languages original", &[fvlang::t("set.twoLangs.o0"), fvlang::t("set.twoLangs.o1"), fvlang::t("set.twoLangs.o2")], two, SetKey::SubLangs);
        b.gap();
        self.addon_row(ui, b, fvcaptions::AddonId::Smooth, fvlang::t("set.smoothAddon"), fvlang::t("set.smoothAddonDesc"), &fvlang::search_words("set.smoothAddon.words"));
        self.words_rows(ui, b);
        // ---------------------------------------------------------------- Buttons
        if b.q.is_empty() && b.page == P::Buttons {
            self.buttons_rows(ui, b);
        } else if b.on(ui, P::Buttons, fvlang::t("set.barButtons"), fvlang::t("set.barButtons.desc"), &format!("buttons bars pills toolbar hide show order reorder customize edit arrange menu items {}", fvlang::t("menu.discord"))) {
            let r = b.row(ui, fvlang::t("set.barButtons"), fvlang::t("set.barButtons.desc"));
            b.button(ui, r, fvlang::t("set.openButtons"), None, fvlang::t("set.openButtonsTip"), BtnLook::Standard, SetAct::GoPage(2));
        }
        b.sw(ui, P::Buttons, fvlang::t("set.tips"), "", "tips tooltips hints notes hover", s.tips, SetKey::Tips);
        // ---------------------------------------------------------------- Keyboard
        if b.on(ui, P::Keyboard, fvlang::t("keys.title"), fvlang::tr(KEYS_HELP), "keys shortcuts hotkeys keyboard reset all") {
            let r = b.row(ui, fvlang::t("keys.title"), fvlang::tr(KEYS_HELP));
            b.button(ui, r, fvlang::t("keys.resetAll"), None, fvlang::t("keys.resetAllTip"), BtnLook::Standard, SetAct::KeysReset);
        }
        b.gap();
        for (i, d) in crate::keys::ACTIONS.iter().enumerate() {
            if !d.built {
                continue;
            }
            if b.on(ui, P::Keyboard, d.label(), "", &format!("key shortcut hotkey {}", d.id)) {
                let r = b.row(ui, d.label(), "");
                let hold = ui.add(r, Kind::Spacer, Style::row().gap(8.0));
                for slot in 0..2usize {
                    let text = self.keys.keys[i].get(slot).map(|c| crate::keys::display(*c)).unwrap_or_default();
                    let tip = if text.is_empty() { fvlang::t("keys.boxEmptyTip") } else { fvlang::t("keys.boxTip") };
                    let kb = ui.add(hold, Kind::KeyBox { keys: text, listening: false }, Style::leaf().w(Size::Px(132.0)));
                    ui.set_name(kb, &fvlang::tf("keys.boxName", &[("action", &d.label().to_string()), ("n", &(slot + 1).to_string())]), tip);
                    b.extra.push((kb, SetAct::KeyBox(i as u8, slot as u8)));
                }
            }
        }
        // ---------------------------------------------------------------- Mouse
        let mo = |bn: &str| s.mouse.iter().find(|(x, _)| x == bn).map(|(_, a)| a.clone()).unwrap_or_default();
        b.dd(ui, P::Mouse, fvlang::t("set.wheel"), fvlang::t("set.wheel.desc"), "scroll wheel zoom next previous", &[fvlang::t("set.wheel.o0"), fvlang::t("set.wheel.o1")], s.wheel_zooms as usize, SetKey::WheelMode);
        let labels: Vec<&str> = super::keys_ui::MOUSE_CHOICES.iter().map(|c| fvlang::tr_from(&["mouse."], c.1)).collect();
        let at = |id: String| super::keys_ui::MOUSE_CHOICES.iter().position(|c| c.0 == id).unwrap_or(0);
        for (bi, (btn, label, desc, words)) in [
            ("back", fvlang::t("set.backBtn"), fvlang::t("set.backBtn.desc"), "back side button thumb previous"),
            ("forward", fvlang::t("set.fwdBtn"), "", "forward side button thumb next"),
            ("middle", fvlang::t("set.middleBtn"), "", "middle button wheel click mute"),
            ("double", fvlang::t("set.doubleClick"), fvlang::t("set.doubleClick.desc"), "double click full screen"),
        ]
        .into_iter()
        .enumerate()
        {
            if b.on(ui, P::Mouse, label, desc, words) {
                b.dd_act(ui, label, desc, &labels, at(mo(btn)), SetAct::Mouse(bi as u8));
            }
        }
        if b.on(ui, P::Mouse, fvlang::t("set.clickVideo"), fvlang::t("set.clickVideo.desc"), "click video play pause hold") {
            b.dd_act(ui, fvlang::t("set.clickVideo"), fvlang::t("set.clickVideo.desc"), &[fvlang::t("set.clickVideo.o0"), fvlang::t("set.clickVideo.o1")], if mo("click") == "play" { 0 } else { 1 }, SetAct::MouseClick);
        }
        // ---------------------------------------------------------------- Speed
        b.seg(ui, P::Speed, fvlang::t("set.preload"), fvlang::t("set.preload.desc"), "preload memory ram fast switching", &[fvlang::t("set.glow.o0"), "1", "2", "3"], s.preload as usize, SetKey::Preload);
        b.sw(ui, P::Speed, fvlang::t("set.keepReady"), fvlang::t("set.keepReady.desc"), "background tray start fast stay ready", s.keep_ready, SetKey::KeepReady);
        b.sw(ui, P::Speed, fvlang::t("set.sleep"), fvlang::t("set.sleep.desc"), "sleep memory minimized let go pictures", s.sleep, SetKey::Sleep);
        // ---------------------------------------------------------------- Default app (FastViewer2-system, system.rs)
        let me = self.hwnd as isize;
        if b.on(ui, P::DefaultApp, fvlang::t("row.openWith"), fvlang::tr(ADD_DESC), "default app open with register file types associate") {
            if b.q.is_empty() {
                crate::system::assoc_refresh_if_old(me);
            }
            let st = crate::system::assoc_status();
            let r = b.row(ui, fvlang::t("row.openWith"), fvlang::tr(ADD_DESC));
            if st.as_ref().map(|s| s.registered && s.points_here).unwrap_or(false) {
                b.button(ui, r, fvlang::t("def.remove"), None, fvlang::t("def.removeTip"), BtnLook::Standard, SetAct::AssocRemove);
            } else {
                b.button(ui, r, fvlang::t("def.add"), None, fvlang::t("def.addTip"), BtnLook::Standard, SetAct::AssocAdd);
            }
        }
        let hint = fvlang::message(&fvsystem::assoc::default_apps_hint(&crate::system::reg_identity()));
        if b.on(ui, P::DefaultApp, fvlang::t("row.makeDefault"), &hint, "default app viewer photo video music player windows settings") {
            let r = b.row(ui, fvlang::t("row.makeDefault"), &hint);
            b.button(ui, r, fvlang::t("def.open"), None, fvlang::t("def.openTip"), BtnLook::Standard, SetAct::DefaultApps);
        }
        if let Some(st) = crate::system::assoc_status() {
            let share = |x: fvsystem::assoc::Share| match x {
                fvsystem::assoc::Share::All => fvlang::t("def.all").to_string(),
                fvsystem::assoc::Share::Some(n, m) => fvlang::tf("def.kinds", &[("n", &n.to_string()), ("m", &m.to_string())]),
                fvsystem::assoc::Share::None => fvlang::t("def.none").to_string(),
            };
            let d = fvlang::tf("def.byMedia", &[("photos", &(share(st.photos)).to_string()), ("videos", &(share(st.videos)).to_string()), ("songs", &(share(st.music)).to_string())]);
            if b.on(ui, P::DefaultApp, fvlang::t("row.opensWith"), &d, "default types photos videos songs music") {
                b.row(ui, fvlang::t("row.opensWith"), &d);
            }
        }
        // ---------------------------------------------------------------- Updates
        let auto = s.line("autoUpdate") != Some("0");
        if b.on(ui, P::Updates, fvlang::t("row.autoUpdate"), fvlang::tr(AUTO_DESC), "update automatic github new version daily") {
            b.sw_act(ui, fvlang::t("row.autoUpdate"), fvlang::tr(AUTO_DESC), auto, SetAct::AutoUpdate);
        }
        {
            use crate::system::Up;
            let v = crate::system::VERSION;
            let (_, up) = crate::system::state();
            let desc = match &up {
                Up::Checking { .. } => fvlang::tf("upd.checkingDesc", &[("v", &v.to_string())]),
                Up::Offer(rel) => fvlang::tf("upd.availableDesc", &[("v", &v.to_string()), ("new", &rel.version.short().to_string())]),
                Up::Downloading { version, part } => fvlang::tf("upd.downloadingDesc", &[("version", &version.to_string()), ("pct", &((part * 100.0) as u32).to_string())]),
                Up::Downloaded { version } | Up::Starting { version } => fvlang::tf("upd.startingDesc", &[("version", &version.to_string())]),
                _ => fvlang::tf("upd.haveDesc", &[("v", &v.to_string())]),
            };
            if b.on(ui, P::Updates, fvlang::t("row.checkNow"), &desc, "update check now version github latest") {
                let r = b.row(ui, fvlang::t("row.checkNow"), &desc);
                if matches!(up, Up::Offer(_)) {
                    b.button(ui, r, fvlang::t("upd.now"), None, fvlang::t("upd.nowTip"), BtnLook::Accent, SetAct::UpdateNow);
                } else {
                    let bt = b.button(ui, r, fvlang::t("upd.check"), None, fvlang::t("upd.checkTip"), BtnLook::Standard, SetAct::CheckNow);
                    ui.nm(bt).enabled = !crate::system::busy() && crate::system::can_check();
                }
            }
        }
        if let Some(one) = crate::system::kept_1x() {
            let v1 = crate::system::kept_1x_version(&one);
            let label = fvlang::tf("upd.goBackRow", &[("v1", &v1.to_string())]);
            let d = fvlang::tf("upd.goBackDesc", &[("v1", &v1.to_string())]);
            if b.on(ui, P::Updates, &label, &d, "go back old version 1.x undo downgrade") {
                let r = b.row(ui, &label, &d);
                let bt = b.button(ui, r, fvlang::t("upd.goBack"), None, &fvlang::tf("upd.goBackTip", &[("v1", &v1.to_string())]), BtnLook::Standard, SetAct::GoBack);
                ui.nm(bt).enabled = !crate::system::busy();
            }
        }
        // ---------------------------------------------------------------- About
        if b.on(ui, P::About, fvlang::t("set.version"), "", "about version build") {
            // (the Custom look by its own name, not "Custom"; no "2.0 (in development)": audit item 19)
            let look = if t.look == LookId::Custom { crate::looks::CustomLook::from_settings(&self.s).map(|c| c.name).filter(|n| !n.trim().is_empty()).unwrap_or_else(|| fvlang::t("look.custom").into()) } else { t.look.name().to_string() };
            b.row(ui, "FastViewer", &fvlang::tf("set.versionDesc", &[("version", &(crate::system::VERSION).to_string()), ("look", &look.to_string())]));
            // the path may break after each "\" (never in the middle of a folder's name)
            let path = crate::settings::path().display().to_string().replace('\\', "\\\u{200B}");
            b.row(ui, fvlang::t("set.settingsFile"), &path);
        }
        self.about_rows(ui, b);
        let credits = crate::system::credits_text();
        if b.on(ui, P::About, fvlang::t("row.credits"), &credits, "credits licence license thanks made with open source") {
            b.row(ui, fvlang::t("row.credits"), &credits);
        }
    }

    /// Settings > Buttons: the bar editor (each pill's buttons with up / down and a switch, a switch for the whole
    /// pill, ready sets, reset, the edit mode over the picture) and the "..." menus' editor. The real bars stay on
    /// screen behind the page, so every change shows at once.
    fn buttons_rows(&mut self, ui: &mut Ui, b: &mut B) {
        use super::baredit::{fixed, item_icon, item_name};
        let t = ui.theme.clone();
        self.set.bar_rows.clear();
        self.set.menu_rows = [Vec::new(), Vec::new()];
        let small = |ui: &mut Ui, parent: Id, icon: char, name: &str| -> Id {
            let bt = ui.add(parent, Kind::Button { label: String::new(), icon: Some(icon), look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(32.0)).h(Size::Px(32.0)));
            ui.set_name(bt, name, name);
            bt
        };
        // 2.0.0 (final check): in a narrow (stacked) window a row's name takes as many lines as it needs and the row
        // grows with it (it ended in "..."; one line still makes the usual 36: the 32 of its buttons + 2 + 2)
        let wrap_names = b.stacked && b.fits();
        let tall = move |st: Style| if wrap_names { st.pad(0.0, 2.0, 0.0, 2.0) } else { st.h(Size::Px(36.0)) };
        // ---- what this is, and the things that act on every bar
        let h = b.holder(ui);
        let col = ui.add(h, Kind::Spacer, Style::col().w(Size::Fill(1.0)).gap(6.0).pad(0.0, 4.0, 0.0, 6.0));
        ui.add(col, Kind::Label { text: fvlang::t("set.barButtons").into(), role: TextRole::Body, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
        b.desc(ui, col, fvlang::t("set.barButtons"), fvlang::tr(BARS_HELP));
        let r1 = ui.add(col, Kind::Spacer, Style::row().gap(8.0).pad(0.0, 6.0, 0.0, 0.0));
        b.button(ui, r1, fvlang::t("btn.editOnPicture"), Some('\u{E8B0}'), fvlang::t("btn.editOnPictureTip"), BtnLook::Accent, SetAct::BarEdit);
        let rs = b.button(ui, r1, fvlang::t("btn.reset"), Some('\u{E72C}'), fvlang::t("btn.resetLookTip"), BtnLook::Standard, SetAct::BarReset);
        ui.nm(rs).enabled = self.bar_changed(&t);
        let r2 = ui.add(col, Kind::Spacer, Style::row().gap(8.0).align(Align::Center).pad(0.0, 2.0, 0.0, 0.0));
        for (i, (name, tip)) in [(fvlang::t("preset.all"), fvlang::t("preset.allTip")), (fvlang::t("preset.essentials"), fvlang::t("preset.essentialsTip")), (fvlang::t("preset.minimal"), fvlang::t("preset.minimalTip"))].into_iter().enumerate() {
            b.button(ui, r2, name, None, tip, BtnLook::Standard, SetAct::BarPreset(i as u8));
        }
        // ---- a card per bar
        let model = self.bar_model(&t);
        for (pi, p) in model.iter().enumerate() {
            let h = b.holder(ui);
            let head = ui.add(h, Kind::Spacer, Style::row().w(Size::Fill(1.0)).gap(12.0).align(Align::Center).pad(0.0, 4.0, 0.0, 4.0));
            let name = match p.av {
                Some(true) => fvlang::tf("bars.forVideos", &[("bar", &p.name.to_string())]),
                Some(false) => fvlang::tf("bars.forPhotos", &[("bar", &p.name.to_string())]),
                None => p.name.to_string(),
            };
            ui.add(head, Kind::Label { text: name, role: TextRole::Strong, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
            // (the bar with the window's own buttons has no switch: it can't be hidden, as in Arrange. Until 20 Dec
            // this switch took Minimize, Maximize and Close away)
            if !self.pill_holds_window(&t, p.id) || crate::util::flag("--bar-switch-old") {
                let sw = ui.add(head, Kind::Switch { on: p.on, label: String::new(), knob: Anim::new(if p.on { 1.0 } else { 0.0 }) }, Style::leaf());
                ui.set_name(sw, &fvlang::tf("bars.show", &[("bar", &p.name.to_string())]), fvlang::t("bars.switchTip"));
                b.extra.push((sw, SetAct::BarPill(pi as u8)));
            }
            if p.on {
                let n_on = p.rows.iter().filter(|r| r.1).count();
                for (ri, (item, on)) in p.rows.iter().enumerate() {
                    let row = ui.add(h, Kind::Spacer, tall(Style::row().w(Size::Fill(1.0)).gap(6.0).align(Align::Center)));
                    ui.add(row, Kind::Label { text: item_icon(*item).to_string(), role: TextRole::RowIcon, wrap: false }, Style::leaf().w(Size::Px(24.0)));
                    ui.add(row, Kind::Label { text: item_name(*item).into(), role: if *on { TextRole::Body } else { TextRole::Secondary }, wrap: wrap_names }, Style::leaf().w(Size::Fill(1.0)));
                    if fixed(*item) {
                        ui.add(row, Kind::Label { text: fvlang::t("bars.alwaysHere").into(), role: TextRole::Secondary, wrap: false }, Style::leaf());
                        continue;
                    }
                    if *on && n_on > 1 {
                        let up = small(ui, row, '\u{E70E}', &fvlang::tf("bars.moveEarlier", &[("item", &(item_name(*item)).to_string())]));
                        ui.nm(up).enabled = ri > 0;
                        b.extra.push((up, SetAct::BarUp(pi as u8, ri as u8)));
                        let down = small(ui, row, '\u{E70D}', &fvlang::tf("bars.moveLater", &[("item", &(item_name(*item)).to_string())]));
                        ui.nm(down).enabled = ri + 1 < n_on;
                        b.extra.push((down, SetAct::BarDown(pi as u8, ri as u8)));
                    }
                    let sw = ui.add(row, Kind::Switch { on: *on, label: String::new(), knob: Anim::new(if *on { 1.0 } else { 0.0 }) }, Style::leaf());
                    ui.set_name(sw, &format!("{}: {}", p.name, item_name(*item)), fvlang::t("bars.offTip"));
                    b.extra.push((sw, SetAct::BarItem(pi as u8, ri as u8)));
                }
            }
            self.set.bar_rows.push((p.id.to_string(), p.rows.iter().map(|r| r.0).collect()));
        }
        // ---- the "..." menus
        ui.add(b.sc, Kind::Spacer, Style::leaf().h(Size::Px(10.0)));
        ui.add(b.sc, Kind::Label { text: fvlang::t("menus.title").into(), role: TextRole::Subtitle, wrap: false }, Style::leaf());
        b.rows = 0;
        b.row(ui, fvlang::t("menus.choose"), fvlang::tr(MENUS_HELP));
        for (mi, (title, defs, video)) in [(fvlang::t("menus.top"), super::menus::TOP, false), (fvlang::t("menus.video"), super::menus::VIDEO, true)].into_iter().enumerate() {
            let h = b.holder(ui);
            let head = ui.add(h, Kind::Spacer, Style::row().w(Size::Fill(1.0)).pad(0.0, 4.0, 0.0, 4.0));
            ui.add(head, Kind::Label { text: title.into(), role: TextRole::Strong, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
            let order = self.menu_order(video);
            let listed: Vec<(&super::menus::MenuDef, bool)> = order.0.iter().filter_map(|(id, on)| defs.iter().find(|d| d.id == id && d.built).map(|d| (d, *on))).collect();
            for (ri, (def, on)) in listed.iter().enumerate() {
                let row = ui.add(h, Kind::Spacer, tall(Style::row().w(Size::Fill(1.0)).gap(6.0).align(Align::Center)));
                ui.add(row, Kind::Label { text: def.icon.to_string(), role: TextRole::RowIcon, wrap: false }, Style::leaf().w(Size::Px(24.0)));
                ui.add(row, Kind::Label { text: def.label().into(), role: if *on { TextRole::Body } else { TextRole::Secondary }, wrap: wrap_names }, Style::leaf().w(Size::Fill(1.0)));
                let up = small(ui, row, '\u{E70E}', &fvlang::tf("menus.moveUp", &[("item", &def.label().to_string())]));
                ui.nm(up).enabled = ri > 0;
                b.extra.push((up, SetAct::MenuUp(video, ri as u8)));
                let down = small(ui, row, '\u{E70D}', &fvlang::tf("menus.moveDown", &[("item", &def.label().to_string())]));
                ui.nm(down).enabled = ri + 1 < listed.len();
                b.extra.push((down, SetAct::MenuDown(video, ri as u8)));
                let sw = ui.add(row, Kind::Switch { on: *on, label: String::new(), knob: Anim::new(if *on { 1.0 } else { 0.0 }) }, Style::leaf());
                ui.set_name(sw, &fvlang::tf("menus.itemName", &[("menu", &title.to_string()), ("item", &def.label().to_string())]), fvlang::t("menus.offTip"));
                b.extra.push((sw, SetAct::MenuSw(video, ri as u8)));
            }
            self.set.menu_rows[mi] = listed.iter().map(|(d, _)| d.id.to_string()).collect();
        }
        let r = b.row(ui, fvlang::t("menus.reset"), "");
        let rb = b.button(ui, r, fvlang::t("btn.reset"), None, fvlang::t("menus.resetTip"), BtnLook::Standard, SetAct::MenuReset);
        ui.nm(rb).enabled = self.s.line("topMenu").is_some() || self.s.line("videoMenu").is_some();
        ui.add(b.sc, Kind::Spacer, Style::leaf().h(Size::Px(6.0)));
    }

    /// After a change on the Buttons page: the bars are built again (they show behind the page) and the page too,
    /// its scroll place kept and the keyboard's place given back to the control of the same name.
    fn buttons_refresh(&mut self, c: &mut Ctx, focus_name: Option<String>) {
        self.build_chrome(c.ui);
        self.rebuild_settings(c.ui);
        if let Some(n) = focus_name {
            let visible = c.ui.focus_visible;
            if let Some(id) = (0..c.ui.nodes.len()).find(|&i| c.ui.alive(i) && c.ui.nodes[i].name == n && c.ui.nodes[i].focusable && c.ui.nodes[i].enabled) {
                c.ui.set_focus(Some(id));
                c.ui.focus_visible = visible;
            }
        }
    }

    /// The look picker: every look on the current picture, the one in use ringed; your Custom look under its own name.
    fn look_cards(&mut self, ui: &mut Ui, b: &mut B) {
        let custom = CustomLook::from_settings(&self.s);
        let looks: Vec<LookId> = LookId::ALL.to_vec();
        // as many 140 px cards as the list's width holds (rail: 232 + 24 beside it), at most 4
        let list_w = if !Self::settings_rail(ui.w) { (ui.w - 48.0).min(640.0) } else if Self::settings_icon_rail(ui.w) { (ui.w - 48.0).min((ui.w * 0.7).clamp(920.0, 1120.0)) - 88.0 } else { (ui.w - 48.0).min((ui.w * 0.7).clamp(920.0, 1120.0)) - 256.0 };
        // 8 looks: one row of 8 when it fits, else rows of up to 4 (never a lone card on a row of 5 + 3)
        let fits = ((list_w - 8.0 + 14.0) / 154.0).floor() as usize;
        let cols = if fits >= 8 { 8 } else { fits.clamp(1, 4) };
        let cur = LookId::parse(&self.s.look);
        let mut row = None;
        for (i, l) in looks.iter().enumerate() {
            if i % cols == 0 {
                row = Some(ui.add(b.sc, Kind::Spacer, Style::row().gap(14.0).pad(0.0, 4.0, 0.0, 4.0)));
            }
            let th = self.card_theme(*l, custom.as_ref());
            let (title, sub) = match l {
                LookId::Custom => match &custom {
                    Some(c) => (c.name.clone(), fvlang::t("look.custom").to_string()),
                    None => (fvlang::t("look.yourOwn").to_string(), fvlang::t("look.makeOne").to_string()),
                },
                l => (l.name().to_string(), String::new()),
            };
            let card = ui.add(row.unwrap(), Kind::LookCard { theme: Box::new(th), title: title.clone(), sub, on: *l == cur }, Style::leaf().w(Size::Px(140.0)).h(Size::Px(124.0)));
            ui.set_name(card, &title, l.describe());
            b.extra.push((card, SetAct::Look(*l)));
        }
    }

    /// A look's token set for its card: the window's dark or light where the look has both.
    fn card_theme(&self, l: LookId, custom: Option<&CustomLook>) -> crate::theme::Theme {
        let dark = looks::is_dark(&self.s, l, custom);
        let o = looks::Opts::now(dark, self.s.glow, self.s.glass);
        let mut t = looks::theme(l, &o, custom);
        if l == LookId::Custom && custom.is_none() {
            let b = LookId::parse(&self.s.look).min_builtin();
            let o = looks::Opts::now(looks::is_dark(&self.s, b, None), self.s.glow, self.s.glass);
            t = looks::theme(b, &o, None);
        }
        t
    }

    // ------------------------------------------------------------------------------------------------ Custom look

    /// An add-on row (1.x's AddAddonCard): what it is, its state ("Ready, works offline" / "23 MB of 190 MB"), one
    /// button (Download (N MB) / Cancel / Remove) and a line that fills while it downloads.
    fn addon_row(&mut self, ui: &mut Ui, b: &mut B, a: fvcaptions::AddonId, title: &str, desc: &str, words: &str) {
        // (24 Dec 2026: the captions rows give their English title: it stood in English in Dutch and Russian Settings)
        let title = if util::flag("--addon-title-old") { title } else { fvlang::tr(title) };
        if !b.on(ui, Page::Videos, title, desc, words) {
            return;
        }
        let addons = super::captions::cap_config().addons;
        let installed = addons.installed(a);
        let busy = self.cap.getting.as_ref().filter(|g| g.dl.id == a);
        // (Smoother video already works with the user's own FrameBoost tools: no row to download it again)
        if a == fvcaptions::AddonId::Smooth && !installed && busy.is_none() && fvcaptions::smooth::rife_dir().is_some() && super::addons::addon_source().is_none() {
            return;
        }
        let d = crate::addon_dl::def(a);
        // (1.x: the large model and Parakeet go with Automatic captions; a failed download says why)
        let mut note = String::new();
        if let Some((id, e)) = &self.cap.addon_error {
            if *id == a {
                note = e.clone();
            }
        }
        if note.is_empty() && !installed && matches!(a, fvcaptions::AddonId::WhisperLarge | fvcaptions::AddonId::Parakeet) && !addons.installed(fvcaptions::AddonId::Whisper) {
            note = fvlang::t("set.addonWith").into();
        }
        // (an older edition of the dictionary: Update instead of Download, and it can still be removed)
        let older = busy.is_none() && addons.outdated(a);
        if older && note.is_empty() {
            note = fvlang::t("set.addonNewer").into();
        }
        let full = if note.is_empty() || busy.is_some() { desc.to_string() } else { format!("{desc}\n{note}") };
        let r = b.row(ui, title, &full);
        let status = match busy {
            Some(g) => fvlang::tf("info.of", &[("i", &(crate::addon_dl::megabytes(g.dl.loaded.load(std::sync::atomic::Ordering::Relaxed))).to_string()), ("n", &(crate::addon_dl::megabytes(g.dl.total)).to_string())]),
            None if installed => fvlang::t("set.addonReady").into(),
            None => String::new(),
        };
        // (status and button in their own row, so the title stays the row's label)
        let side = ui.add(r, Kind::Spacer, Style::row().gap(12.0).align(Align::Center));
        let st = ui.add(side, Kind::Label { text: status, role: TextRole::Secondary, wrap: false }, Style::leaf());
        let (label, look) = if busy.is_some() { (fvlang::t("btn.cancel").to_string(), BtnLook::Standard) } else if installed { (fvlang::t("def.remove").to_string(), BtnLook::Standard) } else { (fvlang::tf(if older { "set.addonUpdate" } else { "set.addonDownload" }, &[("size", &(crate::addon_dl::megabytes(d.size())).to_string())]), BtnLook::Accent) };
        let tip = if busy.is_some() { fvlang::tf("set.addonCancelName", &[("title", &title.to_string())]) } else if installed { fvlang::tf("set.addonRemoveName", &[("title", &title.to_string())]) } else { fvlang::tf(if older { "set.addonUpdateName" } else { "set.addonDownloadName" }, &[("title", &title.to_string())]) };
        if older {
            let name = fvlang::tf("set.addonRemoveName", &[("title", title)]);
            let rm = b.button(ui, side, fvlang::t("def.remove"), None, &name, BtnLook::Standard, SetAct::AddonRemove(a));
            ui.set_name(rm, &name, "");
        }
        let btn = b.button(ui, side, &label, None, &tip, look, SetAct::Addon(a));
        ui.set_name(btn, &tip, "");
        // 2.0.0 (final check): in a narrow window a long state ("Ready, works offline" in Russian) goes above its
        // button instead of ending in "..."
        if b.stacked && b.fits() && ui.measure(side, f32::INFINITY, f32::INFINITY).0 > b.narrow_w(ui) {
            let st = &mut ui.nm(side).style;
            st.dir = crate::ui::Dir::Col;
            st.align = Align::Start;
            st.gap = 6.0;
        }
        let holder = ui.n(r).parent.unwrap_or(r);
        let part = busy.map(|g| g.dl.loaded.load(std::sync::atomic::Ordering::Relaxed) as f32 / g.dl.total.max(1) as f32).unwrap_or(0.0);
        let bar = ui.add(holder, Kind::Progress { value: Some(part), shown: Anim::new(part), segments: 0 }, Style::leaf().w(Size::Fill(1.0)));
        ui.show(bar, busy.is_some());
        self.set.addon_rows.push((a, st, bar));
    }

    /// Learning words (1.34's Settings group): the dictionary, clicking and pausing, the languages, the whole line, the
    /// Yandex key (only when Yandex is chosen), My words.
    fn words_rows(&mut self, ui: &mut Ui, b: &mut B) {
        use fvlang::{search_words, t};
        const P: Page = Page::Videos;
        b.heading(ui, P, t("set.learn"));
        self.addon_row(ui, b, fvcaptions::AddonId::Dictionary, t("set.dict"), t("set.dictDesc"), &search_words("set.dict.words"));
        let on = |l: &str| self.s.line(l).map(|v| v != "0").unwrap_or(true);
        b.sw(ui, P, t("set.clickWords"), t("set.clickWordsDesc"), &search_words("set.clickWords.words"), on("learnWords"), SetKey::LearnWords);
        b.sw(ui, P, t("set.pauseWords"), t("set.pauseWordsDesc"), &search_words("set.pauseWords.words"), on("learnPause"), SetKey::LearnPause);
        b.gap();
        b.dd(ui, P, t("set.ruInto"), t("set.ruIntoDesc"), &search_words("set.into.words"), &[t("set.lang.en"), t("set.lang.nl")], self.words_choice("learnTo", 1), SetKey::LearnTo);
        b.dd(ui, P, t("set.enInto"), "", &search_words("set.into.words"), &[t("set.lang.ru"), t("set.lang.nl")], self.words_choice("learnEnTo", 1), SetKey::LearnEnTo);
        let engine = self.words_choice("lineEngine", 2);
        b.dd(ui, P, t("set.wholeLine"), t("set.wholeLineDesc"), &search_words("set.wholeLine.words"), &[t("set.line.pc"), t("set.line.yandex"), t("set.line.off")], engine, SetKey::LineEngine);
        if engine == 1 && b.on(ui, P, t("set.yandexKey"), t("set.yandexKeyDesc"), &search_words("set.yandexKey.words")) {
            let key = self.yandex_key();
            let r = b.row(ui, t("set.yandexKey"), t("set.yandexKeyDesc"));
            let side = ui.add(r, Kind::Spacer, Style::col().gap(8.0).align(if b.stacked { Align::Start } else { Align::End }));
            // (the box is empty; the key kept shows as dots and its last four letters)
            let hint = if key.is_empty() { t("set.yandexKeyBox").to_string() } else { format!("\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}{}", key.chars().skip(key.chars().count().saturating_sub(4)).collect::<String>()) };
            let tb = ui.add(side, Kind::TextBox(Box::new(crate::textbox::TextBox::new(&hint))), Style::leaf().w(Size::Px(240.0)).h(Size::Px(32.0)));
            ui.set_name(tb, t("set.yandexKey"), "");
            b.extra.push((tb, SetAct::YandexKey));
            let br = ui.add(side, Kind::Spacer, Style::row().gap(8.0).align(Align::Center));
            let forget = b.button(ui, br, t("set.keyForget"), None, "", BtnLook::Standard, SetAct::YandexForget);
            let check = b.button(ui, br, t("set.keyCheck"), None, "", BtnLook::Standard, SetAct::YandexCheck);
            ui.nm(check).enabled = !key.is_empty() && !self.words.key_busy;
            ui.show(forget, !key.is_empty());
            b.fit(ui, r, side);
            let note = ui.add(side, Kind::Label { text: self.words.key_note.clone(), role: TextRole::Secondary, wrap: true }, Style::leaf().max_w(240.0));
            ui.show(note, !self.words.key_note.is_empty());
            self.set.key_row = Some((check, forget, note));
            self.set.key_before = None;
        }
        if b.on(ui, P, t("words.title"), t("set.myWordsDesc"), &search_words("set.myWords.words")) {
            if crate::words::version() == 0 {
                crate::words::load();
            }
            let n = crate::words::count();
            let r = b.row(ui, t("words.title"), t("set.myWordsDesc"));
            let side = ui.add(r, Kind::Spacer, Style::row().gap(12.0).align(Align::Center));
            if n > 0 {
                ui.add(side, Kind::Label { text: fvlang::tn("words.count", n as i64, &[]), role: TextRole::Secondary, wrap: false }, Style::leaf());
            }
            let o = b.button(ui, side, t("set.openWords"), None, "", BtnLook::Standard, SetAct::OpenWords);
            ui.set_name(o, t("action.words"), "");
        }
    }

    /// The key's box, Check and Forget.
    fn words_key_event(&mut self, c: &mut Ctx, a: SetAct, id: Id, ev: &Ev) {
        let show = |v: &mut Self, ui: &mut Ui, note: &str| {
            v.words.key_note = note.to_string();
            let has = !v.yandex_key().is_empty();
            if let Some((check, forget, n)) = v.set.key_row.filter(|k| ui.alive(k.0)) {
                ui.nm(check).enabled = has;
                ui.show(forget, has);
                ui.set_text(n, note);
                ui.show(n, !note.is_empty());
                ui.structure_changed();
                ui.changed(check);
            }
        };
        match (a, ev) {
            (SetAct::YandexKey, Ev::Text(_)) => {
                let typed = match &c.ui.n(id).kind {
                    Kind::TextBox(tb) => tb.text.trim().to_string(),
                    _ => return,
                };
                let now = self.yandex_key();
                let before = self.set.key_before.get_or_insert(now).clone();
                // (emptied again: the key kept before stays)
                self.set_yandex_key(if typed.is_empty() { &before } else { &typed });
                show(self, c.ui, if typed.is_empty() { "" } else { fvlang::t("set.keySaved") });
            }
            (SetAct::YandexKey, Ev::Submit(_)) | (SetAct::YandexCheck, Ev::Click(_)) => self.words_check_key(c),
            (SetAct::YandexForget, Ev::Click(_)) => {
                self.set_yandex_key("");
                self.words.key_note = fvlang::t("set.keyForgotten").into();
                self.rebuild_settings(c.ui);
            }
            _ => {}
        }
    }

    fn custom_rows(&mut self, ui: &mut Ui, b: &mut B) {
        use Page as P;
        let Some(cl) = CustomLook::from_settings(&self.s) else {
            if b.on(ui, P::Custom, fvlang::t("custom.make"), fvlang::t("custom.make.searchDesc"), "custom own make create colours colors palette editor") {
                let r = b.row(ui, fvlang::t("custom.make"), fvlang::t("custom.make.desc"));
                let names: Vec<String> = LookId::BASES.iter().map(|l| l.name().to_string()).collect();
                let cur = LookId::parse(&self.s.look);
                let i = LookId::BASES.iter().position(|l| *l == cur).unwrap_or(0);
                let dd = ui.add(r, Kind::Dropdown { options: names, sel: i }, Style::leaf().w(Size::Px(160.0)));
                ui.set_name(dd, fvlang::t("custom.startFrom"), "");
                b.extra.push((dd, SetAct::EdNewBase));
                b.button(ui, r, fvlang::t("custom.makeIt"), None, fvlang::t("custom.makeItTip"), BtnLook::Accent, SetAct::EdNew);
            }
            if b.on(ui, P::Custom, fvlang::t("custom.import"), fvlang::t("custom.import.searchDesc"), "import share friend fvlook file") {
                let r = b.row(ui, fvlang::t("custom.import"), fvlang::t("custom.import.desc"));
                b.button(ui, r, fvlang::t("custom.importBtn"), Some('\u{E896}'), fvlang::t("custom.importTip"), BtnLook::Standard, SetAct::Import);
            }
            return;
        };
        let th = ui.theme.clone();
        let dark_key = if th.dark || th.look != LookId::Custom { "Dark." } else { "Light." };
        let ed_theme = looks::custom_theme(&cl, &looks::Opts::now(dark_key == "Dark." || !cl.base.has_light(), self.s.glow, self.s.glass));
        // the live preview, name, base, dark / light, undo / redo
        if b.on(ui, P::Custom, fvlang::t("custom.yourLook"), fvlang::t("custom.yourLook.desc"), "custom name base based start from undo redo preview") {
            let r = ui.add(b.sc, Kind::Spacer, Style::row().w(Size::Fill(1.0)).gap(18.0).align(Align::Start).pad(0.0, 6.0, 0.0, 6.0));
            let card = ui.add(r, Kind::LookCard { theme: Box::new(ed_theme.clone()), title: cl.name.clone(), sub: fvlang::tf("look.basedOn", &[("look", &cl.base.name().to_string())]), on: false }, Style::leaf().w(Size::Px(if b.stacked { 200.0 } else { 260.0 })).h(Size::Px(if b.stacked { 160.0 } else { 196.0 })));
            ui.set_name(card, fvlang::t("custom.preview"), "");
            self.set.preview = Some(card);
            let col = ui.add(r, Kind::Spacer, Style::col().w(Size::Fill(1.0)).gap(8.0));
            ui.add(col, Kind::Label { text: fvlang::t("custom.name").into(), role: TextRole::Secondary, wrap: false }, Style::leaf());
            let mut tb = crate::textbox::TextBox::new(fvlang::t("look.myLook"));
            tb.text = cl.name.clone();
            tb.caret = tb.text.len();
            let name = ui.add(col, Kind::TextBox(Box::new(tb)), Style::leaf().w(Size::Fill(1.0)).h(Size::Px(32.0)));
            ui.set_name(name, fvlang::t("custom.nameBox"), "");
            b.extra.push((name, SetAct::EdName));
            ui.add(col, Kind::Label { text: fvlang::t("custom.startFrom").into(), role: TextRole::Secondary, wrap: false }, Style::leaf());
            let names: Vec<String> = LookId::BASES.iter().map(|l| l.name().to_string()).collect();
            let i = LookId::BASES.iter().position(|l| *l == cl.base).unwrap_or(0);
            let dd = ui.add(col, Kind::Dropdown { options: names, sel: i }, Style::leaf().w(Size::Fill(1.0)));
            ui.set_name(dd, fvlang::t("custom.startFrom"), fvlang::t("custom.startFromTip"));
            b.extra.push((dd, SetAct::EdBase));
            let ur = ui.add(col, Kind::Spacer, Style::row().gap(6.0).pad(0.0, 4.0, 0.0, 0.0));
            // (a narrow window: the icons alone, with their names as tips; "Redo" was cut at the window's edge,
            // audit item 16)
            let (lu, lr) = if b.stacked { ("", "") } else { (fvlang::t("edit.undo"), fvlang::t("edit.redo")) };
            let u = b.button(ui, ur, lu, Some('\u{E7A7}'), fvlang::t("custom.undoTip"), BtnLook::Standard, SetAct::Undo);
            ui.nm(u).enabled = !self.set.undo.is_empty();
            let rd = b.button(ui, ur, lr, Some('\u{E7A6}'), fvlang::t("custom.redoTip"), BtnLook::Standard, SetAct::Redo);
            ui.nm(rd).enabled = !self.set.redo.is_empty();
            if self.s.look != "Custom" {
                ui.add(col, Kind::Label { text: fvlang::t("custom.pickIt").into(), role: TextRole::Secondary, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
            }
        }
        if cl.base.has_light() && b.on(ui, P::Custom, fvlang::t("custom.colorsFor"), fvlang::t("custom.colorsFor.searchDesc"), "dark light mode colours colors") {
            let sel = if dark_key == "Dark." { 0 } else { 1 };
            b.seg_act(ui, fvlang::t("custom.colorsFor"), fvlang::t("custom.colorsFor.desc"), &[fvlang::t("set.darkLight.o1"), fvlang::t("set.darkLight.o2")], sel, SetAct::EdMode);
        }
        // palettes
        if b.on(ui, P::Custom, fvlang::t("custom.palette"), fvlang::t("custom.palette.searchDesc"), "palette ready colours colors preset set") {
            let r = b.row(ui, fvlang::t("custom.palette"), fvlang::t("custom.palette.desc"));
            let h = ui.n(r).parent.unwrap_or(b.sc);
            // a few per row (a narrow window gets more rows, never buttons cut off)
            let per = if b.stacked { 3 } else { 5 };
            let mut pr = h;
            for (i, (n, _, _)) in looks::PALETTES.iter().enumerate() {
                let n = fvlang::tr(n);
                if i % per == 0 {
                    pr = ui.add(h, Kind::Spacer, Style::row().gap(6.0).pad(0.0, 0.0, 0.0, 6.0));
                }
                b.button(ui, pr, n, None, &fvlang::tf("custom.usePalette", &[("name", &n.to_string())]), BtnLook::Standard, SetAct::Palette(i as u8));
            }
        }
        // main colours
        b.heading(ui, P::Custom, fvlang::t("custom.colours"));
        for (gi, (name, desc, parts)) in GROUPS.iter().enumerate() {
            // (Ink's Settings have no cards)
            let desc = if *desc == "group.cards.desc" && !looks::drawn(&ed_theme, "CardBg") { "group.cards.descNoCards" } else { *desc };
            let (name, desc) = (fvlang::t(name), fvlang::t(desc));
            if !b.on(ui, P::Custom, name, desc, "colour color main") {
                continue;
            }
            let r = b.row(ui, name, desc);
            let col = looks::shown_first(&ed_theme, parts).unwrap_or_default();
            let changed = parts.iter().any(|p| cl.get(&format!("{dark_key}{p}")).is_some());
            // On every row, greyed while the colour is still the look's own (30 Nov 2026: it was called
            // "Original" and only stood on changed rows, which read as random).
            let rb = b.button(ui, r, fvlang::t("btn.reset"), None, &fvlang::tf("custom.backTo", &[("look", &cl.base.name().to_string())]), BtnLook::Subtle, SetAct::EdGroupReset(gi as u8));
            ui.nm(rb).enabled = changed;
            let sw = ui.add(r, Kind::Swatch { color: col, on: false }, Style::leaf().w(Size::Px(44.0)).h(Size::Px(28.0)));
            ui.set_name(sw, &fvlang::tf("custom.colourName", &[("name", &name.to_string())]), &looks::color_text(col));
            b.extra.push((sw, SetAct::EdGroup(gi as u8)));
            self.set.rows.push((r, parts.to_vec()));
            self.set.swatches.push((sw, parts.to_vec()));
        }
        // text and shape
        b.heading(ui, P::Custom, fvlang::t("custom.textShape"));
        if b.on(ui, P::Custom, fvlang::t("custom.font"), "", "font typeface text letters inter segoe") {
            // only the fonts Windows has (1.x: "when installed"; until 1 Dec 2026 all were listed). A look file's font
            // that is missing here stays listed while it is the chosen one.
            let chosen = cl.get("font").map(|f| f.to_string());
            let list: Vec<&str> = FONT_CHOICES.iter().copied().filter(|f| crate::text::installed(f) || chosen.as_deref() == Some(*f)).collect();
            let i = chosen.as_deref().and_then(|f| list.iter().position(|x| *x == f)).unwrap_or(0);
            self.set.fonts = list.iter().map(|s| s.to_string()).collect();
            let shown: Vec<&str> = list.iter().map(|f| fvlang::tr(f)).collect();
            b.dd_act(ui, fvlang::t("custom.font"), "", &shown, i, SetAct::EdFont);
        }
        if b.on(ui, P::Custom, fvlang::t("custom.titleWeight"), "", "bold title heading weight") {
            let i = cl.get("titleWeight").and_then(|f| WEIGHTS.iter().position(|x| *x == f)).unwrap_or(0);
            b.dd_act(ui, fvlang::t("custom.titleWeight"), "", &WEIGHTS.map(|w| fvlang::tr_from(&["weight.", "custom.likeLook"], w)), i, SetAct::EdWeight);
        }
        if b.on(ui, P::Custom, fvlang::t("custom.corners"), "", "corners round rounded radius square shape") {
            let r = b.row(ui, fvlang::t("custom.corners"), "");
            let v = cl.get("roundness").and_then(|x| x.parse::<f32>().ok()).unwrap_or(th.r_float.min(24.0));
            let rb = b.button(ui, r, fvlang::t("btn.reset"), None, &fvlang::tf("custom.cornersBack", &[("look", &cl.base.name().to_string())]), BtnLook::Subtle, SetAct::EdRoundReset);
            ui.nm(rb).enabled = cl.get("roundness").is_some();
            let sl = ui.add(r, Kind::Slider { value: v, min: 0.0, max: 24.0, step: 1.0, shown: Anim::new(v), drag: false, thumb: Anim::new(0.0) }, Style::leaf().w(Size::Px(180.0)));
            ui.set_name(sl, fvlang::t("custom.corners"), "");
            b.extra.push((sl, SetAct::EdRound));
        }
        // bars: only where a look has bars at the edges that could float instead
        if matches!(cl.base, LookId::Photos | LookId::Clean | LookId::Midnight) && b.on(ui, P::Custom, fvlang::t("custom.bars"), "", "bars docked floating fade scrim") {
            let i = match cl.get("bars") { Some("docked") => 1, Some("floating") => 2, _ => 0 };
            b.seg_act(ui, fvlang::t("custom.bars"), fvlang::t("custom.bars.desc"), &[fvlang::t("custom.likeLook"), fvlang::t("custom.bars.o1"), fvlang::t("custom.bars.o2")], i, SetAct::EdBars);
        }
        if b.on(ui, P::Custom, fvlang::tr(SHADE.0), fvlang::tr(SHADE.1), SHADE.2) {
            b.sw_act(ui, fvlang::tr(SHADE.0), fvlang::tr(SHADE.1), cl.get("barShade") == Some("on"), SetAct::EdShade);
        }
        if b.on(ui, P::Custom, fvlang::t("custom.seeThrough"), "", "see-through transparent glass blur desktop window") {
            let i = match cl.get("seeThrough") { Some("on") => 1, Some("off") => 2, _ => 0 };
            b.seg_act(ui, fvlang::t("custom.seeThrough"), fvlang::t("custom.seeThrough.desc"), &[fvlang::t("custom.likeLook"), fvlang::t("custom.on"), fvlang::t("custom.off")], i, SetAct::EdSee);
        }
        if b.on(ui, P::Custom, fvlang::t("custom.icons"), "", "icons lines glyphs symbols") {
            let i = match cl.get("icons") { Some("segoe") => 1, Some("lines") => 2, _ => 0 };
            b.seg_act(ui, fvlang::t("custom.icons"), "", &[fvlang::t("custom.likeLook"), fvlang::t("custom.icons.windows"), fvlang::t("custom.icons.lines")], i, SetAct::EdIcons);
        }
        b.heading(ui, P::Custom, fvlang::t("custom.motion"));
        if b.on(ui, P::Custom, fvlang::t("custom.motionStyle"), "", "motion animation style smooth subtle springy calm snappy bounce") {
            let mut opts = vec![fvlang::t("custom.likeLook").to_string()];
            opts.extend(MotionStyle::ALL.iter().map(|m| m.name().to_string()));
            let i = cl.get("motionStyle").and_then(MotionStyle::from_id).and_then(|m| MotionStyle::ALL.iter().position(|x| *x == m)).map(|p| p + 1).unwrap_or(0);
            let o: Vec<&str> = opts.iter().map(|s| s.as_str()).collect();
            b.dd_act(ui, fvlang::t("custom.motionStyle"), fvlang::t("custom.motionStyle.desc"), &o, i, SetAct::EdMotion);
        }
        if b.on(ui, P::Custom, fvlang::t("custom.animSpeed"), "", "speed animation fast slow motion") {
            let i = cl.get("motionSpeed").and_then(|v| SPEEDS_M.iter().position(|(_, x)| *x == v)).unwrap_or(0);
            let o: Vec<&str> = SPEEDS_M.iter().map(|(n, _)| fvlang::tr_from(&["speed.", "custom.likeLook"], n)).collect();
            b.dd_act(ui, fvlang::t("custom.animSpeed"), "", &o, i, SetAct::EdSpeed);
        }
        // every part on its own
        b.heading(ui, P::Custom, fvlang::t("custom.everyColour"));
        if b.on(ui, P::Custom, fvlang::t("custom.showEvery"), "", "all colours colors parts every advanced") {
            let r = ui.add(b.sc, Kind::Spacer, Style::col().w(Size::Fill(1.0)).pad(0.0, 4.0, 0.0, 4.0));
            let id = ui.add(r, Kind::Switch { on: self.set.show_all, label: fvlang::t("custom.showEvery").into(), knob: Anim::new(if self.set.show_all { 1.0 } else { 0.0 }) }, Style::leaf().w(Size::Fill(1.0)));
            b.extra.push((id, SetAct::EdShowAll));
        }
        let searching = !b.q.is_empty();
        if self.set.show_all || searching {
            for (pi, (part, label)) in PARTS.iter().enumerate() {
                let label = fvlang::t(label);
                if !looks::drawn(&ed_theme, part) {
                    continue;
                }
                if !b.on(ui, P::Custom, label, part, "colour color part") {
                    continue;
                }
                let r = b.row(ui, label, "");
                let col = looks::shown(&ed_theme, part).unwrap_or_default();
                let rb = b.button(ui, r, fvlang::t("btn.reset"), None, &fvlang::tf("custom.backTo", &[("look", &cl.base.name().to_string())]), BtnLook::Subtle, SetAct::EdPartReset(pi as u16));
                ui.nm(rb).enabled = cl.get(&format!("{dark_key}{part}")).is_some();
                let sw = ui.add(r, Kind::Swatch { color: col, on: false }, Style::leaf().w(Size::Px(44.0)).h(Size::Px(28.0)));
                ui.set_name(sw, &fvlang::tf("custom.colourName", &[("name", &label.to_string())]), &looks::color_text(col));
                b.extra.push((sw, SetAct::EdPart(pi as u16)));
                self.set.rows.push((r, vec![part]));
                self.set.swatches.push((sw, vec![part]));
            }
        }
        // readability
        let warn = looks::readability(&ed_theme);
        if !warn.is_empty() && b.on(ui, P::Custom, fvlang::t("custom.hardToRead"), "", "contrast readability warning hard read") {
            let what: Vec<String> = warn.iter().map(|(w, r)| fvlang::tf("custom.ratio", &[("what", &w.to_string()), ("ratio", &format!("{:.1}", r))])).collect();
            ui.add(b.sc, Kind::Label { text: fvlang::tf("custom.hardToReadText", &[("list", &(what.join(", ")).to_string())]), role: TextRole::Secondary, wrap: true }, Style::leaf().w(Size::Fill(1.0)).pad(0.0, 6.0, 0.0, 6.0));
        }
        // share and start over
        b.heading(ui, P::Custom, fvlang::t("custom.share"));
        if b.on(ui, P::Custom, fvlang::t("custom.shareRow"), "", "share export import friend fvlook file start over reset") {
            let r = b.row(ui, fvlang::t("custom.shareRow"), fvlang::t("custom.shareRow.desc"));
            let h = ui.n(r).parent.unwrap_or(b.sc);
            let br = ui.add(h, Kind::Spacer, Style::row().gap(8.0).pad(0.0, 0.0, 0.0, 8.0));
            b.button(ui, br, fvlang::t("custom.export"), Some('\u{EDE1}'), fvlang::t("custom.exportTip"), BtnLook::Standard, SetAct::Export);
            b.button(ui, br, fvlang::t("custom.importBtn"), Some('\u{E896}'), fvlang::t("custom.useFileTip"), BtnLook::Standard, SetAct::Import);
            b.button(ui, br, fvlang::t("custom.startOver"), Some('\u{E72C}'), fvlang::t("custom.startOverTip"), BtnLook::Standard, SetAct::StartOver);
            b.stack_if_wide(ui, br);
        }
    }

    pub(super) fn close_settings(&mut self, ui: &mut Ui) {
        ui.marks.clear();
        ui.toasts_low = false;
        self.picker_close(ui);
        self.flash_stop(ui);
        ui.glass_page = None;
        if let Some((page, _, _)) = self.settings_page.take() {
            ui.set_focus(None);
            ui.remove(page);
        }
        self.set.extra.clear();
        self.set.addon_rows.clear(); // (their ids were kept: a download's progress was written into whatever got them)
        self.set.search = None;
        self.set.glass_preview = false;
        self.set.glass_holder = None;
        self.set.glass_drop_at = None;
        self.settings_blur(ui);
        self.sync_hidden(ui);
    }

    /// Another page: its rows fade in, slight and quick (the look's fast time; nothing with Animations off). The
    /// side list and the title stay as they are, so only the page itself changes.
    pub(super) fn settings_page_fade(&mut self, ui: &mut Ui) {
        let ms = ui.theme.motion.ms(ui.theme.motion.fast);
        let Some(s) = self.settings_scroll.filter(|&s| ui.alive(s)) else { return };
        if ms > 0.0 {
            let f = &mut ui.nm(s).fade;
            f.set(0.0);
            f.to(1.0, ms, Curve::Out3);
            ui.touch(s);
        }
    }
    /// A new page starts at its top (the rail did this; "Open Buttons" and the tests kept the old page's offset).
    fn settings_to_top(&mut self, ui: &mut Ui) {
        if let Some(s) = self.settings_scroll {
            if let Kind::Scroll(sc) = &mut ui.nm(s).kind {
                sc.offset.set(0.0);
            }
            ui.layout_dirty = true;
        }
    }
    /// Tests: another page the way a click on the side list goes to it.
    pub fn t_settings_go(&mut self, c: &mut Ctx, page: usize) {
        let before = self.set.cur;
        self.set.cur = Page::ALL[page.min(Page::ALL.len() - 1)];
        self.set.query.clear();
        self.rebuild_settings(c.ui);
        if before != self.set.cur {
            self.settings_to_top(c.ui);
            self.settings_page_fade(c.ui);
        }
    }
    /// Tests (`--test moretext`): the explanations on the page (Secondary labels) and the More / Less links.
    pub fn t_texts(&self, ui: &Ui) -> (Vec<String>, Vec<(Id, String, String)>) {
        let (mut texts, mut links) = (Vec::new(), Vec::new());
        let Some((page, ..)) = self.settings_page.as_ref() else { return (texts, links) };
        let mut st = vec![*page];
        while let Some(id) = st.pop() {
            if !ui.alive(id) {
                continue;
            }
            let n = ui.n(id);
            match &n.kind {
                Kind::Label { text, role: TextRole::Secondary, .. } => texts.push(text.clone()),
                Kind::Button { label, look: BtnLook::Link, .. } => links.push((id, label.clone(), n.name.clone())),
                _ => {}
            }
            st.extend(n.children.iter().rev().copied());
        }
        links.reverse();
        (texts, links)
    }
    /// Tests (`allswitches`): the switches on the open page, top to bottom: (id, name or row label, on, enabled, box).
    pub fn t_page_switches(&self, ui: &Ui) -> Vec<(Id, String, bool, bool, crate::util::Rect)> {
        let mut out = Vec::new();
        let Some((page, ..)) = self.settings_page.as_ref() else { return out };
        let mut st = vec![*page];
        // the nearest label before a switch names it when the switch has no name of its own
        let mut last_label = String::new();
        while let Some(id) = st.pop() {
            if !ui.alive(id) || !ui.n(id).shown {
                continue;
            }
            let n = ui.n(id);
            match &n.kind {
                Kind::Label { text, role: TextRole::Body | TextRole::Strong, .. } => last_label = text.clone(),
                Kind::Switch { on, .. } => {
                    let name = if n.name.is_empty() { last_label.clone() } else { n.name.clone() };
                    out.push((id, name, *on, n.enabled, n.rect));
                }
                _ => {}
            }
            st.extend(n.children.iter().rev().copied());
        }
        out
    }
    /// Tests: the Settings list's box on screen and how far it is scrolled.
    pub fn t_settings_view(&self, ui: &Ui) -> Option<(crate::util::Rect, f32)> {
        let s = self.settings_scroll.filter(|&s| ui.alive(s))?;
        let off = match &ui.n(s).kind {
            Kind::Scroll(sc) => sc.offset.target(),
            _ => 0.0,
        };
        Some((ui.n(s).rect, off))
    }
    /// Tests: the settings as this window holds them (text) and as saved in both files.
    pub fn t_settings_texts(&self) -> (String, String) {
        (self.s.text(), crate::settings::all_text())
    }
    pub fn t_set_click(&mut self, c: &mut Ctx, id: Id) {
        self.settings_event(c, &Ev::Click(id));
    }
    pub fn t_settings_fade(&self, ui: &Ui) -> Option<(f32, bool)> {
        self.settings_scroll.filter(|&s| ui.alive(s)).map(|s| (ui.n(s).fade.peek(), ui.n(s).fade.done()))
    }

    pub(super) fn rebuild_settings(&mut self, ui: &mut Ui) {
        if self.settings_page.is_some() {
            SETTINGS_BUILDS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let off = self.settings_scroll.filter(|&s| ui.alive(s)).and_then(|s| if let Kind::Scroll(sc) = &ui.n(s).kind { Some(sc.offset.target()) } else { None });
            let search_focus = self.set.search.map(|s| ui.focus == Some(s)).unwrap_or(false);
            // (where the caret stood in the search box: every letter typed builds the page again, and the caret
            // jumped to the end when typing in the middle of the words. 20 Dec)
            let search_caret = self.set.search.filter(|&s| ui.alive(s)).and_then(|s| if let Kind::TextBox(tb) = &ui.n(s).kind { Some((tb.text.clone(), tb.caret, tb.anchor)) } else { None });
            let picker_parts = self.set.picker.as_ref().map(|p| p.parts.clone());
            ui.close_menu(); // (an open drop-down's owner goes with the page)
            self.close_settings(ui);
            self.set.rebuilding = true;
            self.open_settings(ui);
            self.set.rebuilding = false;
            if let (Some(o), Some(s)) = (off, self.settings_scroll) {
                if let Kind::Scroll(sc) = &mut ui.nm(s).kind {
                    sc.offset.set(o);
                }
                ui.layout_dirty = true;
            }
            if search_focus {
                ui.set_focus(self.set.search);
            }
            if let (Some(s), Some((text, caret, anchor))) = (self.set.search, search_caret) {
                if let Kind::TextBox(tb) = &mut ui.nm(s).kind {
                    if tb.text == text && !crate::util::flag("--search-caret-old") {
                        tb.caret = caret.min(text.len());
                        tb.anchor = anchor.min(text.len());
                    }
                }
            }
            // no fade-in of its own: the window's crossfade covers the change
            if let Some((page, _, _)) = &self.settings_page {
                let p = *page;
                ui.layer(p).opacity.set(1.0);
            }
            let _ = picker_parts;
        }
    }

    /// Frosted Settings over a playing video: the compositor blurs the video itself, every frame (no snapshot, so it
    /// keeps moving at full speed). Clear glass and looks without blur: the video stays sharp under the dark layer.
    /// Tests: the Glass slider moved to `v` (0..100), the way a drag reports it.
    pub fn t_glass_slider(&mut self, c: &mut Ctx, v: f32) -> bool {
        let Some(id) = self.set.extra.iter().find(|(_, a)| *a == SetAct::Glass).map(|(i, _)| *i) else { return false };
        self.settings_event(c, &Ev::Value(id, v))
    }

    /// The Glass slider's live preview on (pressed or dragged) or off (let go): Settings fades out (like iPhone's
    /// Control Center sliders), the
    /// file's bars come back over the real picture, and the slider floats on its own glass pill (which shows the
    /// glass too). Off: Settings comes back; the pill's own layer goes once it has (`glass_drop_at`).
    #[allow(dead_code)]
    pub(super) fn glass_preview(&mut self, ui: &mut Ui, on: bool) {
        if self.set.glass_preview == on || self.settings_page.is_none() {
            return;
        }
        let Some(holder) = self.set.glass_holder.filter(|&h| ui.alive(h)) else { return };
        let Some((page, ..)) = self.settings_page.clone() else { return };
        self.set.glass_preview = on;
        let mo = ui.theme.motion.clone();
        if on {
            self.set.glass_drop_at = None;
            if ui.nodes[holder].layer.is_none() {
                ui.make_layer(holder, 24.0);
            }
            if let Kind::Panel { fill, edge, shadow, .. } = &mut ui.nm(holder).kind {
                *fill = Fill::Glass;
                *edge = true;
                *shadow = true;
            }
            ui.changed(holder);
            // (the glass inside Settings' page is skipped: the page has the picture under it already; not now)
            ui.glass_page = None;
            ui.layer(page).opacity.to_comp(0.0, mo.ms(mo.fast), Curve::Out3);
        } else {
            if let Kind::Panel { fill, edge, shadow, .. } = &mut ui.nm(holder).kind {
                *fill = Fill::None;
                *edge = false;
                *shadow = false;
            }
            ui.changed(holder);
            ui.glass_page = Some(page);
            ui.layer(page).opacity.to_comp(1.0, mo.ms(mo.normal), Curve::Out3);
            self.set.glass_drop_at = Some(anim::now() + mo.ms(mo.normal) as f64 / 1000.0 + 0.05);
        }
        util::log(&format!("glass preview {}", if on { "on" } else { "off" }));
        self.sync_hidden(ui);
        self.settings_blur(ui);
    }

    /// The pill's own layer goes once Settings is back (a layer inside the scrolling page would not be clipped by it).
    pub(super) fn glass_drop_due(&mut self, ui: &mut Ui) {
        if self.set.glass_drop_at.map(|t| anim::now() >= t).unwrap_or(false) {
            self.set.glass_drop_at = None;
            if let Some(h) = self.set.glass_holder {
                ui.drop_layer(h);
            }
        }
    }

    /// Tests: the Glass value set as the slider does it live (0..1), Settings open or not.
    pub fn t_glass_value(&mut self, c: &mut Ctx, g: f32) {
        self.s.glass = g;
        self.s.clear_glass = g < 0.5;
        c.ui.theme.frost = g;
        super::touch_all(c.ui);
        self.settings_blur(c.ui);
    }
    /// Tests: the Glass slider pressed / dragged to `v` (`done` = let go), the way the mouse does it.
    pub fn t_glass_drag(&mut self, c: &mut Ctx, v: f32, done: bool) -> bool {
        let Some(id) = self.set.extra.iter().find(|(_, a)| *a == SetAct::Glass).map(|(i, _)| *i) else { return false };
        if let Kind::Slider { drag, .. } = &mut c.ui.nm(id).kind {
            *drag = !done;
        }
        if done { self.settings_event(c, &Ev::SliderDone(id)) } else { self.settings_event(c, &Ev::Value(id, v)) }
    }
    /// Tests: (preview on, Settings' opacity target, the pill has its own layer, the blur on the video behind).
    pub fn t_glass_state(&self, ui: &mut Ui) -> (bool, f32, bool, f32) {
        let op = self.settings_page.as_ref().map(|(p, ..)| ui.layer(*p).opacity.target()).unwrap_or(-1.0);
        let lay = self.set.glass_holder.map(|h| ui.alive(h) && ui.nodes[h].layer.is_some()).unwrap_or(false);
        (self.set.glass_preview, op, lay, ui.video_blur)
    }

    pub(super) fn settings_blur(&mut self, ui: &mut Ui) {
        // (the Glass slider: a video behind Settings blurred as much as the picture would be; not while the slider
        // is dragged: then the real picture shows, as without Settings)
        let want = self.settings_page.is_some() && !self.set.glass_preview && ui.video_live.is_some() && ui.theme.frost > 0.002;
        let b = if want { 22.0 * ui.theme.frost } else { 0.0 };
        if (ui.video_blur - b).abs() > 0.001 {
            ui.video_blur = b;
            ui.base_dirty = true;
        }
    }

    // ------------------------------------------------------------------------------------------------ events

    /// Settings' own events; true = handled.
    pub(super) fn settings_event(&mut self, c: &mut Ctx, ev: &Ev) -> bool {
        let Some((_, done, map)) = &self.settings_page else { return false };
        let (done, map) = (*done, map.clone());
        let act = |id: Id| self.set.extra.iter().find(|(m, _)| *m == id).map(|(_, a)| *a);
        match ev {
            Ev::Click(id) if *id == done => {
                self.close_settings(c.ui);
                return true;
            }
            Ev::Select(id, i) => {
                if let Some((_, k)) = map.iter().find(|(m, _)| m == id) {
                    self.setting_changed(c, *k, *i, false);
                    return true;
                }
            }
            Ev::Toggle(id, on) => {
                if let Some((_, k)) = map.iter().find(|(m, _)| m == id) {
                    self.setting_changed(c, *k, 0, *on);
                    return true;
                }
            }
            _ => {}
        }
        let id = match ev {
            Ev::Click(id) | Ev::Select(id, _) | Ev::Toggle(id, _) | Ev::Text(id) | Ev::Submit(id) | Ev::Value(id, _) | Ev::Pad(id, _, _) | Ev::PadDone(id) | Ev::Keys(id) | Ev::SliderDone(id) => *id,
            _ => return false,
        };
        if let Some((_, b, _)) = self.set.notice {
            if id == b {
                self.notice_undo(c);
                return true;
            }
        }
        let Some(a) = act(id) else { return false };
        // a click anywhere else closes the colour picker
        if !matches!(a, SetAct::PkPad(_) | SetAct::PkHex | SetAct::PkReady(_) | SetAct::PkOriginal | SetAct::PkEye | SetAct::EdGroup(_) | SetAct::EdPart(_)) && matches!(ev, Ev::Click(_) | Ev::Select(..) | Ev::Toggle(..)) {
            self.picker_close(c.ui);
        }
        match (a, ev) {
            (SetAct::Nav, Ev::Select(_, i)) | (SetAct::PageDrop, Ev::Select(_, i)) => {
                let before = self.set.cur;
                self.set.cur = Page::ALL[(*i).min(Page::ALL.len() - 1)];
                self.set.query.clear();
                self.rebuild_settings(c.ui);
                if let Some(s) = self.settings_scroll {
                    if let Kind::Scroll(sc) = &mut c.ui.nm(s).kind {
                        sc.offset.set(0.0);
                    }
                }
                if before != self.set.cur {
                    self.settings_page_fade(c.ui);
                }
            }
            (SetAct::Search, Ev::Text(_)) => {
                let q = match self.set.search.map(|s| &c.ui.n(s).kind) {
                    Some(Kind::TextBox(tb)) => tb.text.clone(),
                    _ => String::new(),
                };
                if q != self.set.query {
                    self.set.query = q;
                    self.rebuild_settings(c.ui);
                    if let Some(s) = self.settings_scroll {
                        if let Kind::Scroll(sc) = &mut c.ui.nm(s).kind {
                            sc.offset.set(0.0);
                        }
                    }
                }
            }
            (SetAct::KeyBox(a, slot), Ev::Keys(_)) => {
                use crate::keys::{self, Combo};
                let cleared = matches!(&c.ui.n(id).kind, Kind::KeyBox { keys, .. } if keys.is_empty());
                let combo = if cleared { None } else { c.ui.last_key.map(|(vk, sh, ct, al)| Combo { vk, mods: if ct { keys::CTRL } else { 0 } | if sh { keys::SHIFT } else { 0 } | if al { keys::ALT } else { 0 } }) };
                let lost = self.keys.set(a as usize, slot as usize, combo);
                self.keys.save(&mut self.s);
                self.save();
                if let (Some(o), Some(k)) = (lost, combo) {
                    let rest = if self.keys.keys[o].is_empty() { fvlang::t("keys.noKeyNow") } else { fvlang::t("keys.keepsOther") };
                    c.ui.toast(&fvlang::tf("keys.wasUsed", &[("key", &(keys::display(k)).to_string()), ("action", &(keys::ACTIONS[o].label()).to_string()), ("rest", &rest.to_string())]), '\u{E765}');
                }
                // the boxes show the keys as they are now; tooltips and menus too
                self.rebuild_settings(c.ui);
                self.build_chrome(c.ui);
            }
            (SetAct::KeysReset, Ev::Click(_)) => {
                self.keys.reset();
                self.keys.save(&mut self.s);
                self.save();
                self.rebuild_settings(c.ui);
                self.build_chrome(c.ui);
                c.ui.toast(fvlang::t("keys.resetDone"), '\u{E765}');
            }
            (SetAct::Mouse(bi), Ev::Select(_, i)) => {
                let btn = ["back", "forward", "middle", "double"][(bi as usize).min(3)];
                let act = super::keys_ui::MOUSE_CHOICES[(*i).min(super::keys_ui::MOUSE_CHOICES.len() - 1)].0;
                self.set_mouse(btn, act);
                self.save();
            }
            (SetAct::MouseClick, Ev::Select(_, i)) => {
                self.set_mouse("click", if *i == 0 { "play" } else { "none" });
                self.save();
            }
            (SetAct::More(i), Ev::Click(_)) => {
                if let Some(label) = self.set.more_rows.get(i as usize).cloned() {
                    if let Some(k) = self.set.more_open.iter().position(|l| *l == label) {
                        self.set.more_open.remove(k);
                    } else {
                        self.set.more_open.push(label.clone());
                    }
                    self.rebuild_settings(c.ui);
                    // the keyboard stays on the link of the same row
                    if let Some(k) = self.set.more_rows.iter().position(|l| *l == label) {
                        if let Some((id, _)) = self.set.extra.iter().find(|(_, a)| *a == SetAct::More(k as u16)) {
                            if c.ui.focus.is_some() {
                                c.ui.set_focus(Some(*id));
                            }
                        }
                    }
                }
            }
            (SetAct::AutoUpdate, Ev::Toggle(_, on)) => {
                self.s.set_line("autoUpdate", if *on { "1" } else { "0" });
                self.save();
            }
            (SetAct::CheckNow, Ev::Click(_)) => {
                crate::system::check(self.hwnd as isize, true);
                self.rebuild_settings(c.ui);
            }
            (SetAct::UpdateNow, Ev::Click(_)) => self.update_now(c),
            (SetAct::GoBack, Ev::Click(_)) => self.go_back_ask(c),
            (SetAct::AssocAdd, Ev::Click(_)) => crate::system::assoc_add(self.hwnd as isize, false),
            (SetAct::AssocRemove, Ev::Click(_)) => crate::system::assoc_remove(self.hwnd as isize),
            (SetAct::DefaultApps, Ev::Click(_)) => crate::system::assoc_add(self.hwnd as isize, true),
            (SetAct::CopyReport, Ev::Click(_)) => crate::system::copy_report(self.hwnd as isize),
            (SetAct::StatsMore, Ev::Click(_)) => {
                self.set.stats_all = !self.set.stats_all;
                self.rebuild_settings(c.ui);
            }
            (SetAct::CopyDiagnostics, Ev::Click(_)) => about::copy_diagnostics(self.hwnd as isize),
            (SetAct::GoPage(n), Ev::Click(_)) => {
                let before = self.set.cur;
                self.set.cur = Page::ALL[(n as usize).min(Page::ALL.len() - 1)];
                self.set.query.clear();
                self.rebuild_settings(c.ui);
                if before != self.set.cur {
                    self.settings_to_top(c.ui);
                    self.settings_page_fade(c.ui);
                }
            }
            (SetAct::BarPill(..) | SetAct::BarItem(..) | SetAct::BarUp(..) | SetAct::BarDown(..) | SetAct::BarPreset(_) | SetAct::BarReset | SetAct::MenuSw(..) | SetAct::MenuUp(..) | SetAct::MenuDown(..) | SetAct::MenuReset, Ev::Click(_) | Ev::Toggle(..)) => {
                let t = c.ui.theme.clone();
                let name = Some(c.ui.n(id).name.clone());
                let on = matches!(ev, Ev::Toggle(_, true));
                let pill = |s: &Self, pi: u8| s.set.bar_rows.get(pi as usize).cloned();
                match a {
                    SetAct::BarPill(pi) => {
                        if let Some((p, _)) = pill(self, pi) {
                            self.bar_set_pill(&t, &p, on);
                        }
                    }
                    SetAct::BarItem(pi, ri) => {
                        if let Some((p, rows)) = pill(self, pi) {
                            if let Some(it) = rows.get(ri as usize) {
                                self.bar_set_item(&t, &p, *it, on, None);
                            }
                        }
                    }
                    SetAct::BarUp(pi, ri) | SetAct::BarDown(pi, ri) => {
                        if let Some((p, rows)) = pill(self, pi) {
                            if let Some(it) = rows.get(ri as usize) {
                                self.bar_move_item(&t, &p, *it, if matches!(a, SetAct::BarUp(..)) { -1 } else { 1 });
                            }
                        }
                    }
                    SetAct::BarPreset(n) => self.bar_preset(&t, n as usize),
                    SetAct::BarReset => self.bar_reset(&t),
                    SetAct::MenuSw(video, ri) | SetAct::MenuUp(video, ri) | SetAct::MenuDown(video, ri) => {
                        let defs = if video { super::menus::VIDEO } else { super::menus::TOP };
                        let rows = self.set.menu_rows[video as usize].clone();
                        let mut order = self.menu_order(video);
                        if let Some(idn) = rows.get(ri as usize) {
                            if let Some(i) = order.0.iter().position(|(x, _)| x == idn) {
                                let built = |x: &str| defs.iter().any(|d| d.id == x && d.built);
                                match a {
                                    SetAct::MenuSw(..) => order.0[i].1 = on,
                                    SetAct::MenuUp(..) => {
                                        if let Some(j) = (0..i).rev().find(|&j| built(&order.0[j].0)) {
                                            order.0.swap(i, j);
                                        }
                                    }
                                    _ => {
                                        if let Some(j) = (i + 1..order.0.len()).find(|&j| built(&order.0[j].0)) {
                                            order.0.swap(i, j);
                                        }
                                    }
                                }
                                self.set_menu_order(video, &order);
                            }
                        }
                    }
                    _ => {
                        self.s.remove_line("topMenu");
                        self.s.remove_line("videoMenu");
                        self.save();
                    }
                }
                self.buttons_refresh(c, name);
            }
            (SetAct::Addon(a), Ev::Click(_)) => self.addon_press(c, a),
            (SetAct::AddonRemove(a), Ev::Click(_)) => self.addon_remove(c, a),
            (SetAct::YandexKey | SetAct::YandexCheck | SetAct::YandexForget, _) => self.words_key_event(c, a, id, ev),
            (SetAct::OpenWords, Ev::Click(_)) => self.words_toggle(c),
            (SetAct::BarEdit, Ev::Click(_)) => {
                self.close_settings(c.ui);
                self.edit_start(c);
            }
            (SetAct::Suggest(i), Ev::Click(_)) => {
                self.set.query = SUGGEST[(i as usize).min(SUGGEST.len() - 1)].into();
                self.rebuild_settings(c.ui);
                c.ui.set_focus(self.set.search);
            }
            (SetAct::Look(l), Ev::Click(_)) => self.pick_look(c, l),
            (SetAct::EdNew, Ev::Click(_)) => {
                let base = self.set_new_base();
                let sn = self.snap();
                self.push_undo(sn);
                let cl = CustomLook { name: fvlang::t("look.myLook").into(), base, values: Vec::new() };
                self.apply_custom(c, cl, true);
            }
            (SetAct::EdNewBase, Ev::Select(_, i)) => self.new_base = LookId::BASES[(*i).min(LookId::BASES.len() - 1)],
            (SetAct::EdName, Ev::Text(_)) => {
                let name = match &c.ui.n(id).kind {
                    Kind::TextBox(tb) => tb.text.trim().chars().take(40).collect::<String>(),
                    _ => return true,
                };
                if let Some(mut cl) = CustomLook::from_settings(&self.s) {
                    cl.name = if name.is_empty() { fvlang::t("look.myLook").into() } else { name };
                    cl.to_settings(&mut self.s);
                    self.save();
                    if let Some(p) = self.set.preview {
                        if let Kind::LookCard { title, .. } = &mut c.ui.nm(p).kind {
                            *title = cl.name.clone();
                        }
                        c.ui.touch(p);
                    }
                }
            }
            (SetAct::EdBase, Ev::Select(_, i)) => self.edit(c, true, |cl| cl.base = LookId::BASES[(*i).min(LookId::BASES.len() - 1)]),
            (SetAct::EdMode, Ev::Select(_, i)) => {
                let sn = self.snap();
                self.push_undo(sn);
                let old = self.s.clone();
                self.s.look_mode = if *i == 0 { 1 } else { 2 };
                self.apply_settings(c, &old);
                self.save();
            }
            (SetAct::EdFont, Ev::Select(_, i)) => {
                let f = self.set.fonts.get(*i).cloned().unwrap_or_default();
                self.edit(c, false, |cl| cl.set("font", if *i == 0 || f.is_empty() { None } else { Some(f) }))
            }
            (SetAct::EdWeight, Ev::Select(_, i)) => self.edit(c, false, |cl| cl.set("titleWeight", if *i == 0 { None } else { Some(WEIGHTS[*i].to_string()) })),
            (SetAct::Glass, Ev::Value(_, v)) => {
                // live while dragging: only the frost changes (no new token set, no crossfade); saved once it rests
                let g = (v / 100.0).clamp(0.0, 1.0);
                self.s.glass = g;
                self.s.clear_glass = g < 0.5;
                c.ui.theme.frost = g;
                // (Settings stays as it is while the slider is dragged: 5 Dec, the Settings fade removed;
                // `glass_preview` is no longer called)
                super::touch_all(c.ui);
                self.settings_blur(c.ui);
                self.glass_save_due = Some(anim::now() + 0.4);
            }
            (SetAct::Glass, Ev::SliderDone(_)) => {}
            (SetAct::EdRound, Ev::Value(_, v)) => {
                let v = v.round();
                self.edit(c, false, |cl| cl.set("roundness", Some(format!("{v}"))));
            }
            (SetAct::EdRoundReset, Ev::Click(_)) => self.edit(c, true, |cl| cl.set("roundness", None)),
            (SetAct::EdBars, Ev::Select(_, i)) => self.edit(c, true, |cl| cl.set("bars", [None, Some("docked".to_string()), Some("floating".to_string())][(*i).min(2)].clone())),
            (SetAct::EdSee, Ev::Select(_, i)) => self.edit(c, false, |cl| cl.set("seeThrough", [None, Some("on".to_string()), Some("off".to_string())][(*i).min(2)].clone())),
            (SetAct::EdIcons, Ev::Select(_, i)) => self.edit(c, false, |cl| cl.set("icons", [None, Some("segoe".to_string()), Some("lines".to_string())][(*i).min(2)].clone())),
            (SetAct::EdMotion, Ev::Select(_, i)) => self.edit(c, false, |cl| cl.set("motionStyle", if *i == 0 { None } else { Some(MotionStyle::ALL[(*i - 1).min(4)].id().to_string()) })),
            (SetAct::EdSpeed, Ev::Select(_, i)) => self.edit(c, false, |cl| cl.set("motionSpeed", if *i == 0 { None } else { Some(SPEEDS_M[(*i).min(7)].1.to_string()) })),
            (SetAct::EdShade, Ev::Toggle(_, on)) => {
                let on = *on;
                self.edit(c, true, |cl| cl.set("barShade", on.then(|| "on".to_string())));
            }
            (SetAct::EdShowAll, Ev::Toggle(_, on)) => {
                self.set.show_all = *on;
                self.rebuild_settings(c.ui);
            }
            (SetAct::EdGroup(g), Ev::Click(_)) => {
                let parts = GROUPS[g as usize].2.to_vec();
                self.picker_open(c, id, parts);
            }
            (SetAct::EdPart(p), Ev::Click(_)) => {
                let parts = vec![PARTS[p as usize].0];
                self.picker_open(c, id, parts);
            }
            (SetAct::EdGroupReset(g), Ev::Click(_)) => {
                let k = self.mode_key(c.ui);
                self.edit(c, true, |cl| {
                    for p in GROUPS[g as usize].2 {
                        cl.set_color(k, p, None);
                    }
                });
            }
            (SetAct::EdPartReset(p), Ev::Click(_)) => {
                let k = self.mode_key(c.ui);
                self.edit(c, true, |cl| cl.set_color(k, PARTS[p as usize].0, None));
            }
            (SetAct::Palette(i), Ev::Click(_)) => {
                let name = CustomLook::from_settings(&self.s).map(|c| c.name).unwrap_or_else(|| fvlang::t("look.myLook").into());
                if let Some(cl) = looks::palette_look(i as usize, &name) {
                    let sn = self.snap();
                    self.push_undo(sn);
                    self.apply_custom(c, cl, true);
                }
            }
            (SetAct::Undo, Ev::Click(_)) => self.look_undo(c),
            (SetAct::Redo, Ev::Click(_)) => self.look_redo(c),
            (SetAct::StartOver, Ev::Click(_)) => {
                if let Some(cl) = CustomLook::from_settings(&self.s) {
                    let sn = self.snap();
                    self.push_undo(sn);
                    self.apply_custom(c, CustomLook { name: cl.name, base: cl.base, values: Vec::new() }, true);
                    c.ui.toast(fvlang::t("custom.startedOver"), I_DONE);
                }
            }
            (SetAct::Export, Ev::Click(_)) => {
                if let Some(cl) = CustomLook::from_settings(&self.s) {
                    let text = cl.to_file();
                    let name: String = cl.name.chars().map(|ch| if "\\/:*?\"<>|".contains(ch) { '_' } else { ch }).collect::<String>() + ".fvlook";
                    let nm = cl.name.clone();
                    c.acts.push(Act::Call(Box::new(move |h| {
                        if let Some(p) = shell::save_text(h, &name, "fvlook", fvlang::t("dialog.fvlook"), &text) {
                            crate::app::post_note(h, &fvlang::tf("custom.exported", &[("name", &nm.to_string()), ("file", &(p.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default()).to_string())]), false);
                        }
                    })));
                }
            }
            (SetAct::Import, Ev::Click(_)) => {
                c.acts.push(Act::Call(Box::new(move |h| {
                    if let Some(p) = shell::open_one(h, "fvlook", fvlang::t("dialog.fvlook")) {
                        crate::app::post_open(h, &p);
                    }
                })));
            }
            (SetAct::PkPad(m), Ev::Pad(_, fx, fy)) => self.picker_pad(c, m, *fx, *fy),
            (SetAct::PkPad(_), Ev::PadDone(_)) => {
                if let Some(sn) = self.set.picker.as_mut().and_then(|p| p.drag_snap.take()) {
                    self.push_undo(sn);
                }
                self.save();
            }
            (SetAct::PkHex, Ev::Text(_)) | (SetAct::PkHex, Ev::Submit(_)) => {
                let txt = match &c.ui.n(id).kind {
                    Kind::TextBox(tb) => tb.text.clone(),
                    _ => return true,
                };
                if let Some(col) = looks::parse_color(&txt) {
                    let sn = self.snap();
                    self.push_undo(sn);
                    self.picker_set(c, col, false);
                    self.save();
                }
            }
            (SetAct::PkReady(i), Ev::Click(_)) => {
                let a = self.set.picker.as_ref().map(|p| p.hsva.3).unwrap_or(1.0);
                let sn = self.snap();
                self.push_undo(sn);
                self.picker_set(c, Color::hex(READY[i as usize]).alpha(a), true);
                self.save();
            }
            (SetAct::PkOriginal, Ev::Click(_)) => {
                let k = self.mode_key(c.ui);
                let parts = self.set.picker.as_ref().map(|p| p.parts.clone()).unwrap_or_default();
                self.edit(c, false, |cl| {
                    for p in &parts {
                        cl.set_color(k, p, None);
                    }
                });
                if !parts.is_empty() {
                    let col = looks::shown_first(&c.ui.theme, &parts).unwrap_or_default();
                    self.picker_show(c.ui, col);
                }
            }
            (SetAct::PkEye, Ev::Click(_)) => self.eyedrop_start(c),
            (SetAct::PkClose, Ev::Click(_)) => self.picker_close(c.ui),
            _ => return false,
        }
        true
    }

    fn set_new_base(&self) -> LookId {
        self.new_base
    }

    fn mode_key(&self, ui: &Ui) -> &'static str {
        if ui.theme.dark { "Dark." } else { "Light." }
    }

    /// Changes the Custom look (one undo step) and uses it at once. `structural`: Settings is rebuilt (rows may differ).
    fn edit(&mut self, c: &mut Ctx, structural: bool, f: impl FnOnce(&mut CustomLook)) {
        let Some(mut cl) = CustomLook::from_settings(&self.s) else { return };
        let sn = self.snap();
        f(&mut cl);
        if Some(&cl) == sn.custom.as_ref() && self.s.look == "Custom" {
            return;
        }
        self.push_undo(sn);
        self.apply_custom(c, cl, structural);
    }

    /// Writes a Custom look into the settings, makes it the look in use and shows it.
    fn apply_custom(&mut self, c: &mut Ctx, cl: CustomLook, structural: bool) {
        let old = self.s.clone();
        cl.to_settings(&mut self.s);
        self.s.look = "Custom".into();
        self.flash_stop(c.ui);
        if structural || old.look != "Custom" {
            self.apply_settings(c, &old);
        } else {
            self.retheme(c, &old);
        }
        self.save();
    }

    /// A colour or shape change of the Custom look while Settings stays as it is: new token set, swatches and preview
    /// follow (rebuilding Settings would end a drag on the colour picker).
    fn retheme(&mut self, c: &mut Ctx, old: &Settings) {
        let layout_before = (c.ui.theme.layout, c.ui.theme.photo_bar_full, c.ui.theme.main_btn, c.ui.theme.r_float, c.ui.theme.lines);
        set_theme(c, &self.s);
        self.sync_round(c);
        if layout_before != (c.ui.theme.layout, c.ui.theme.photo_bar_full, c.ui.theme.main_btn, c.ui.theme.r_float, c.ui.theme.lines) {
            self.build_chrome(c.ui);
        }
        let _ = old;
        self.sync_swatches(c.ui);
        self.settings_blur(c.ui);
    }

    /// Swatches and the preview card take the current colours.
    fn sync_swatches(&mut self, ui: &mut Ui) {
        let th = self.set.flash_base.clone().unwrap_or_else(|| ui.theme.clone());
        for (sw, parts) in self.set.swatches.clone() {
            if !ui.alive(sw) {
                continue;
            }
            let col = looks::shown_first(&th, &parts).unwrap_or_default();
            if let Kind::Swatch { color, .. } = &mut ui.nm(sw).kind {
                *color = col;
            }
            ui.touch(sw);
        }
        if let Some(p) = self.set.preview.filter(|&p| ui.alive(p)) {
            let t = ui.theme.clone();
            if let Kind::LookCard { theme, .. } = &mut ui.nm(p).kind {
                **theme = t;
            }
            ui.touch(p);
        }
    }

    /// A look card was clicked: use that look (a crossfade, like every look change). "Your own" without a Custom look
    /// makes one from the look in use and opens the editor.
    fn pick_look(&mut self, c: &mut Ctx, l: LookId) {
        if l == LookId::Custom && CustomLook::from_settings(&self.s).is_none() {
            self.new_base = LookId::parse(&self.s.look).min_builtin();
            self.set.cur = Page::Custom;
            self.rebuild_settings(c.ui);
            return;
        }
        if self.s.look == l.id() {
            return;
        }
        let sn = self.snap();
        self.push_undo(sn);
        let i = LookId::ALL.iter().position(|x| *x == l).unwrap_or(0);
        self.setting_changed(c, SetKey::Look, i, false);
    }

    pub(super) fn look_undo(&mut self, c: &mut Ctx) {
        let Some(sn) = self.set.undo.pop() else { return };
        let now = self.snap();
        self.set.redo.push(now);
        self.restore_and_show(c, &sn);
    }
    pub(super) fn look_redo(&mut self, c: &mut Ctx) {
        let Some(sn) = self.set.redo.pop() else { return };
        let now = self.snap();
        self.set.undo.push(now);
        self.restore_and_show(c, &sn);
    }
    fn restore_and_show(&mut self, c: &mut Ctx, sn: &Snap) {
        let old = self.s.clone();
        self.restore(sn);
        self.picker_close(c.ui);
        self.flash_stop(c.ui);
        self.apply_settings(c, &old);
        self.save();
        if self.settings_page.is_some() && look_sig(&old) == look_sig(&self.s) {
            self.rebuild_settings(c.ui);
        }
    }

    // ------------------------------------------------------------------------------------------------ .fvlook files

    /// A .fvlook file (Import..., dropped or opened): a preview of it on the current picture first ("Use it" /
    /// "Cancel"); used, it comes with a notice and one-click Undo (a friend's look can be tried and undone).
    pub(super) fn import_look(&mut self, c: &mut Ctx, p: &Path) {
        let text = std::fs::read(p).map(|b| String::from_utf8_lossy(&b).into_owned()).unwrap_or_default();
        let Some((cl, skipped)) = CustomLook::from_file(&text) else {
            c.ui.toast(fvlang::t("custom.notLookFile"), '\u{E7BA}');
            return;
        };
        if self.test.is_some() && !util::flag("--ask-import") {
            return self.import_use(c, cl, skipped, p);
        }
        let n = cl.values.iter().filter(|(k, _)| k.starts_with("Dark.") || k.starts_with("Light.")).count();
        let body = if skipped > 0 {
            fvlang::tn("custom.importBodySkipped", n as i64, &[("look", cl.base.name()), ("skipped", &skipped.to_string())])
        } else {
            fvlang::tn("custom.importBody", n as i64, &[("look", cl.base.name())])
        };
        let card = c.ui.dialog(&fvlang::tf("custom.useTitle", &[("name", &cl.name.to_string())]), &body, &[(fvlang::t("custom.useIt"), BtnLook::Accent), (fvlang::t("btn.cancel"), BtnLook::Standard)]);
        // the look on the current picture, between the words and the buttons
        let dark = !cl.base.has_light() || c.ui.theme.dark;
        let th = looks::custom_theme(&cl, &looks::Opts::now(dark, self.s.glow, self.s.glass));
        let row = c.ui.add(card, Kind::Spacer, Style::row().w(Size::Fill(1.0)).justify(Align::Center));
        let pv = c.ui.add(row, Kind::LookCard { theme: Box::new(th), title: cl.name.clone(), sub: fvlang::tf("look.basedOn", &[("look", &cl.base.name().to_string())]), on: false }, Style::leaf().w(Size::Px(300.0)).h(Size::Px(222.0)));
        c.ui.set_name(pv, fvlang::t("custom.lookPreview"), "");
        {
            let pv = row;
            let kids = &mut c.ui.nm(card).children;
            if let Some(i) = kids.iter().position(|&k| k == pv) {
                kids.remove(i);
                kids.insert(2.min(kids.len()), pv);
            }
        }
        c.ui.layout_dirty = true;
        self.set.import = Some((card, cl, skipped, p.to_path_buf()));
    }

    /// The import dialog's answer (button 0 = Use it).
    pub(super) fn import_answer(&mut self, c: &mut Ctx, card: Id, b: usize) -> bool {
        match self.set.import.take() {
            Some((d, cl, skipped, p)) if d == card => {
                if b == 0 {
                    self.import_use(c, cl, skipped, &p);
                }
                true
            }
            other => {
                self.set.import = other;
                false
            }
        }
    }

    fn import_use(&mut self, c: &mut Ctx, cl: CustomLook, skipped: usize, p: &Path) {
        let sn = self.snap();
        self.push_undo(sn);
        let name = cl.name.clone();
        self.apply_custom(c, cl, true);
        let extra = if skipped > 0 { fvlang::tf("custom.usingExtra", &[("skipped", &skipped.to_string())]) } else { String::new() };
        self.notice(c.ui, &fvlang::tf("custom.usingLook", &[("name", &name.to_string()), ("extra", &extra.to_string())]));
        util::log(&format!("look: imported {} ({skipped} lines skipped)", p.display()));
    }

    /// A notice with an Undo button (bottom centre, over everything), gone after 8 s.
    fn notice(&mut self, ui: &mut Ui, text: &str) {
        if let Some((n, _, _)) = self.set.notice.take() {
            if ui.alive(n) {
                ui.remove(n);
            }
        }
        let p = ui.add(ui.root, Kind::Panel { fill: Fill::Pop, radius: 22.0, edge: true, shadow: true }, Style::row().h(Size::Px(44.0)).pad(18.0, 0.0, 6.0, 0.0).gap(12.0).align(Align::Center).abs(Align::Center, Align::Start, 0.0, ui.menu_top + 6.0));
        // (a narrow window: at the bottom; at the top it covered the page title and Done)
        if ui.w < 640.0 {
            // (2.0.0 final check: 16 above the bottom edge; with -16 it lay 16 below it, half out of the window.
            // `--notice-old` = before)
            // (76: clear of a bar along the bottom edge too)
            let y = if crate::util::flag("--notice-old") { -16.0 } else { 76.0 };
            ui.nm(p).style = Style::row().h(Size::Px(44.0)).pad(18.0, 0.0, 6.0, 0.0).gap(12.0).align(Align::Center).abs(Align::Center, Align::End, 0.0, y);
        }
        ui.set_name(p, fvlang::t("set.look"), "");
        ui.make_layer(p, 24.0);
        let mo = ui.theme.motion.clone();
        let l = ui.layer(p);
        l.opacity.set(0.0);
        l.opacity.to_comp(1.0, mo.ms(mo.normal), Curve::Out3);
        ui.add(p, Kind::Label { text: text.into(), role: TextRole::Body, wrap: false }, Style::leaf());
        // (as wide as its word needs: 96 cut Russian's)
        let st = ui.theme.body;
        let bw = (ui.text.layout(fvlang::t("edit.undo"), st, f32::INFINITY).w.ceil() + 52.0).max(96.0);
        let b = ui.add(p, Kind::Button { label: fvlang::t("edit.undo").into(), icon: Some('\u{E7A7}'), look: BtnLook::Standard, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(bw)).h(Size::Px(32.0)));
        ui.set_name(b, fvlang::t("edit.undo"), fvlang::t("custom.noticeUndoTip"));
        self.set.notice = Some((p, b, anim::clock() + 8.0));
    }

    pub(super) fn notice_undo(&mut self, c: &mut Ctx) {
        if let Some((n, _, _)) = self.set.notice.take() {
            if c.ui.alive(n) {
                c.ui.remove(n);
            }
        }
        self.look_undo(c);
    }

    /// Timers of Settings: the notice's end, the hover flash.
    pub(super) fn settings_tick(&mut self, c: &mut Ctx) {
        let now = anim::clock();
        if let Some((n, _, until)) = self.set.notice {
            if now >= until || !c.ui.alive(n) {
                self.set.notice = None;
                if c.ui.alive(n) {
                    let mo = c.ui.theme.motion.clone();
                    let l = c.ui.layer(n);
                    l.closing = true;
                    l.opacity.to_comp(0.0, mo.ms(mo.normal), Curve::Out3);
                }
            }
        }
        if self.settings_page.is_none() {
            return;
        }
        // pointing at a colour row (or picking it): what that colour changes flashes, on the preview and the window
        let (mx, my) = c.ui.mouse;
        let hovered = if c.ui.mouse_in { self.set.rows.iter().find(|(r, _)| c.ui.alive(*r) && c.ui.n(*r).rect.contains(mx, my)).map(|(_, p)| p.clone()) } else { None };
        let want = self.set.picker.as_ref().map(|p| p.parts.clone()).or(hovered);
        // one flash per colour pointed at: it starts at once, and pointing at the same colour again (or keeping the
        // pointer there) flashes nothing more until the pointer has been on something else
        if want.is_some() && want == self.set.flashed && self.set.flash.is_none() {
            return;
        }
        match (&want, &self.set.flash) {
            (Some(w), Some((f, _))) if w == f => {}
            (Some(w), _) => {
                if self.set.flash_base.is_none() {
                    self.set.flash_base = Some(c.ui.theme.clone());
                }
                self.set.flash = Some((w.clone(), now));
                self.set.flash_k = -1.0;
            }
            (None, _) => {
                self.set.flashed = None;
                if self.set.flash.is_some() {
                    self.flash_stop(c.ui);
                }
                return;
            }
        }
        if let (Some((parts, t0)), Some(base)) = (self.set.flash.clone(), self.set.flash_base.clone()) {
            // one clean flash towards the opposite brightness (black <-> white): visible on any colour, never a tint
            let Some(k) = flash_curve(now - t0, c.ui.theme.motion.mode) else {
                // done: the real colours again, and quiet until the pointer moves on
                let _ = parts;
                self.flash_stop(c.ui);
                return;
            };
            // nothing visible changed since the last frame: no redraw
            if (k - self.set.flash_k).abs() < 0.004 {
                return;
            }
            self.set.flash_k = k;
            let mut t = base.clone();
            for p in &parts {
                // (also where the look's own colour isn't used yet: that is what a new one would change)
                t.own |= looks::OWN.iter().find(|o| o.0 == *p).map(|o| o.1).unwrap_or(0);
                if let (Some(slot), Some(orig)) = (looks::part_mut(&mut t, p), looks::shown(&base, p)) {
                    let to = if orig.luminance() > 0.4 { Color::grey(0.0, orig.a.max(0.85)) } else { Color::grey(1.0, orig.a.max(0.85)) };
                    *slot = orig.mix(to, 0.7 * k);
                }
            }
            if let Some(pv) = self.set.preview.filter(|&p| c.ui.alive(p)) {
                if let Kind::LookCard { theme, .. } = &mut c.ui.nm(pv).kind {
                    **theme = t.clone();
                }
                c.ui.touch(pv);
            }
            // the window too (only while it is the Custom look being edited)
            if self.s.look == "Custom" {
                c.ui.theme = t;
                touch_all(c.ui);
            }
        }
    }


    fn flash_stop(&mut self, ui: &mut Ui) {
        // what flashed (or was flashing) doesn't flash again while it stays pointed at (a picker drag, a retheme)
        if let Some((p, _)) = self.set.flash.take() {
            self.set.flashed = Some(p);
        }
        if let Some(base) = self.set.flash_base.take() {
            let mode = ui.theme.motion.mode;
            ui.theme = base;
            ui.theme.motion.mode = mode;
            touch_all(ui);
            if let Some(pv) = self.set.preview.filter(|&p| ui.alive(p)) {
                let t = ui.theme.clone();
                if let Kind::LookCard { theme, .. } = &mut ui.nm(pv).kind {
                    **theme = t;
                }
                ui.touch(pv);
            }
        }
    }

    // ------------------------------------------------------------------------------------------------ colour picker

    fn picker_open(&mut self, c: &mut Ctx, swatch: Id, parts: Vec<&'static str>) {
        if self.set.picker.as_ref().map(|p| p.swatch == swatch).unwrap_or(false) {
            self.picker_close(c.ui);
            return;
        }
        self.picker_close(c.ui);
        // make sure there is a Custom look to change
        if CustomLook::from_settings(&self.s).is_none() {
            return;
        }
        let Some((page, _, _)) = self.settings_page else { return };
        let ui = &mut *c.ui;
        self.flash_stop(ui);
        let col = looks::shown_first(&ui.theme, &parts).unwrap_or_default();
        let sr = ui.n(swatch).rect;
        // 2.0.0 (final check): in a window too low for it the colour square gets lower and the card may start at the
        // window's top, so Done, Reset and the ready colours stay in the window (in a 400 x 300 window everything
        // under the sliders was cut off. `--picker-fit-old` = before)
        let pfit = !crate::util::flag("--picker-fit-old");
        let pad_h = if pfit { (150.0 - (392.0 - (ui.h - 16.0)).max(0.0)).max(40.0) } else { 150.0 };
        let (cw, ch) = (268.0, 392.0 - (150.0 - pad_h));
        let top = if pfit && ch > ui.h - 64.0 { 8.0 } else { 56.0 };
        // beside its swatch (left of it), centred on it and kept inside the window, so the swatch and its row stay
        // in view; a narrow window: below the swatch, or above it, and always inside the window
        let fit_y = |y: f32| y.clamp(top, (ui.h - ch - 8.0).max(top));
        let (x, y) = if sr.x - 12.0 - cw >= 8.0 {
            (sr.x - 12.0 - cw, fit_y(sr.cy() - ch / 2.0))
        } else {
            let x = (sr.r() - cw).clamp(8.0, (ui.w - cw - 8.0).max(8.0));
            (x, fit_y(if sr.b() + 8.0 + ch < ui.h - 8.0 { sr.b() + 8.0 } else { sr.y - 8.0 - ch }))
        };
        // abs places inside the page's padding: window coordinates minus the page's own left / top padding
        let pp = ui.n(page).style.pad;
        let pr = ui.n(page).rect;
        let (x, y) = (x - pp[0] - pr.x, y - pp[1] - pr.y);
        let card = ui.add(page, Kind::Panel { fill: Fill::FlyoutSolid, radius: ui.theme.r_menu.max(4.0), edge: true, shadow: true }, Style::col().w(Size::Px(cw)).pad_all(14.0).gap(10.0).abs(Align::Start, Align::Start, x, y));
        ui.set_name(card, fvlang::t("picker.name"), "");
        let (h, s, v) = crate::paint::to_hsv(col);
        let sv = ui.add(card, Kind::ColorPad { mode: 0, h, s, v, a: col.a }, Style::leaf().w(Size::Fill(1.0)).h(Size::Px(pad_h)));
        ui.set_name(sv, fvlang::t("picker.shade"), "");
        let hue = ui.add(card, Kind::ColorPad { mode: 1, h, s, v, a: col.a }, Style::leaf().w(Size::Fill(1.0)).h(Size::Px(16.0)));
        ui.set_name(hue, fvlang::t("picker.colour"), "");
        let al = ui.add(card, Kind::ColorPad { mode: 2, h, s, v, a: col.a }, Style::leaf().w(Size::Fill(1.0)).h(Size::Px(16.0)));
        ui.set_name(al, fvlang::t("picker.seeThrough"), "");
        let row = ui.add(card, Kind::Spacer, Style::row().w(Size::Fill(1.0)).gap(6.0).align(Align::Center));
        let mut tb = crate::textbox::TextBox::new("#RRGGBB");
        tb.text = looks::color_text(col);
        tb.caret = tb.text.len();
        let hex = ui.add(row, Kind::TextBox(Box::new(tb)), Style::leaf().w(Size::Fill(1.0)).h(Size::Px(32.0)));
        ui.set_name(hex, fvlang::t("picker.code"), fvlang::t("picker.codeTip"));
        let eye = ui.add(row, Kind::Button { label: String::new(), icon: Some('\u{EF3C}'), look: BtnLook::Standard, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(36.0)).h(Size::Px(32.0)));
        ui.set_name(eye, fvlang::t("picker.eyedrop"), fvlang::t("picker.eyedropTip"));
        let grid = ui.add(card, Kind::Spacer, Style::col().gap(6.0));
        let mut extra = vec![(sv, SetAct::PkPad(0)), (hue, SetAct::PkPad(1)), (al, SetAct::PkPad(2)), (hex, SetAct::PkHex), (eye, SetAct::PkEye)];
        for r in 0..2 {
            let gr = ui.add(grid, Kind::Spacer, Style::row().gap(6.0));
            for i in 0..8 {
                let k = r * 8 + i;
                let sw = ui.add(gr, Kind::Swatch { color: Color::hex(READY[k]), on: false }, Style::leaf().w(Size::Px(25.0)).h(Size::Px(25.0)));
                ui.set_name(sw, &looks::color_text(Color::hex(READY[k])), "");
                extra.push((sw, SetAct::PkReady(k as u8)));
            }
        }
        let br = ui.add(card, Kind::Spacer, Style::row().w(Size::Fill(1.0)).gap(6.0));
        let orig = ui.add(br, Kind::Button { label: fvlang::t("btn.reset").into(), icon: None, look: BtnLook::Standard, toggle: None, on: Anim::new(0.0) }, Style::leaf().h(Size::Px(32.0)));
        ui.set_name(orig, fvlang::t("btn.reset"), fvlang::t("picker.resetTip"));
        Self::spacer(ui, br);
        let close = ui.add(br, Kind::Button { label: fvlang::t("btn.done").into(), icon: None, look: BtnLook::Accent, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(84.0)).h(Size::Px(32.0)));
        ui.set_name(close, fvlang::t("btn.done"), fvlang::t("picker.doneTip"));
        extra.push((orig, SetAct::PkOriginal));
        extra.push((close, SetAct::PkClose));
        ui.make_layer(card, 24.0);
        let mo = ui.theme.motion.clone();
        let l = ui.layer(card);
        l.opacity.set(0.0);
        l.opacity.to_comp(1.0, mo.ms(mo.fast), Curve::Out3);
        if mo.moves() {
            l.dy.set(-6.0);
            l.dy.to_comp(0.0, mo.ms(mo.normal), mo.curve);
        }
        self.set.extra.extend(extra);
        self.set.picker = Some(Picker { card, parts, hsva: (h, s, v, col.a), original: col, pads: [sv, hue, al], hex, swatch, drag_snap: None });
        if let Kind::Swatch { on, .. } = &mut ui.nm(swatch).kind {
            *on = true;
        }
        ui.touch(swatch);
    }

    pub(super) fn picker_close(&mut self, ui: &mut Ui) {
        if self.set.eyedrop {
            util::eyedrop_hook(HWND(self.hwnd as _), false);
        }
        if let Some(p) = self.set.picker.take() {
            if ui.alive(p.card) {
                ui.remove(p.card);
            }
            if ui.alive(p.swatch) {
                if let Kind::Swatch { on, .. } = &mut ui.nm(p.swatch).kind {
                    *on = false;
                }
                ui.touch(p.swatch);
            }
            let ids: Vec<Id> = p.pads.iter().copied().chain([p.hex]).collect();
            self.set.extra.retain(|(i, a)| !ids.contains(i) && !matches!(a, SetAct::PkReady(_) | SetAct::PkOriginal | SetAct::PkClose | SetAct::PkEye));
        }
        self.set.eyedrop = false;
    }

    fn picker_pad(&mut self, c: &mut Ctx, m: u8, fx: f32, fy: f32) {
        let Some(p) = self.set.picker.as_mut() else { return };
        if p.drag_snap.is_none() {
            p.drag_snap = Some(Snap { look: self.s.look.clone(), mode: self.s.look_mode, custom: CustomLook::from_settings(&self.s) });
        }
        let (mut h, mut s, mut v, mut a) = p.hsva;
        match m {
            0 => {
                s = fx;
                v = 1.0 - fy;
            }
            1 => h = fx,
            _ => a = fx,
        }
        p.hsva = (h, s, v, a);
        let col = crate::paint::hsv(h, s, v).alpha(a);
        let snap = self.set.picker.as_ref().and_then(|p| p.drag_snap.as_ref().map(|s| Snap { look: s.look.clone(), mode: s.mode, custom: s.custom.clone() }));
        self.picker_set(c, col, false);
        // (the first colour of a Custom look that wasn't in use puts it in use: the page is built anew, the pad is gone and
        // its "let go" never comes: neither saved nor undone; second code review, P5)
        if self.set.picker.is_none() {
            if let Some(sn) = snap {
                self.push_undo(sn);
            }
            self.save();
        }
    }

    /// The picker's colour goes into the Custom look (live) and its fields follow.
    fn picker_set(&mut self, c: &mut Ctx, col: Color, move_hsv: bool) {
        let Some(p) = self.set.picker.as_ref() else { return };
        let parts = p.parts.clone();
        let k = self.mode_key(c.ui);
        let txt = looks::color_text(col);
        if let Some(mut cl) = CustomLook::from_settings(&self.s) {
            for part in &parts {
                cl.set_color(k, part, Some(txt.clone()));
            }
            let old = self.s.clone();
            cl.to_settings(&mut self.s);
            self.s.look = "Custom".into();
            self.flash_stop(c.ui);
            if old.look != "Custom" {
                self.apply_settings(c, &old);
            } else {
                self.retheme(c, &old);
            }
        }
        if move_hsv {
            let (h, s, v) = crate::paint::to_hsv(col);
            if let Some(p) = self.set.picker.as_mut() {
                p.hsva = (h, s, v, col.a);
            }
        }
        self.picker_show(c.ui, col);
    }

    /// The picker's pads, code and swatch show `col`.
    fn picker_show(&mut self, ui: &mut Ui, col: Color) {
        let Some(p) = self.set.picker.as_ref() else { return };
        let (h, s, v, a) = p.hsva;
        let (pads, hex, swatch) = (p.pads, p.hex, p.swatch);
        for id in pads {
            if let Kind::ColorPad { h: ph, s: ps, v: pv, a: pa, .. } = &mut ui.nm(id).kind {
                (*ph, *ps, *pv, *pa) = (h, s, v, a);
            }
            ui.touch(id);
        }
        if ui.focus != Some(hex) {
            if let Kind::TextBox(tb) = &mut ui.nm(hex).kind {
                tb.text = looks::color_text(col);
                tb.caret = tb.text.len();
            }
            ui.touch(hex);
        }
        if ui.alive(swatch) {
            if let Kind::Swatch { color, .. } = &mut ui.nm(swatch).kind {
                *color = col;
            }
            ui.touch(swatch);
        }
    }

    /// The eyedropper: Settings steps aside so the picture shows; the next click picks the colour under it.
    fn eyedrop_start(&mut self, c: &mut Ctx) {
        if self.set.picker.is_none() {
            return;
        }
        self.set.eyedrop = true;
        if let Some((page, _, _)) = self.settings_page {
            let mo = c.ui.theme.motion.clone();
            c.ui.layer(page).opacity.to_comp(0.0, mo.ms(mo.fast), Curve::Out3);
        }
        util::eyedrop_hook(HWND(self.hwnd as _), true);
        c.ui.toast(fvlang::t("custom.eyedrop"), '\u{EF3C}');
    }

    /// The eyedropper's click outside the window (the hook's message: a screen point, or a right click = cancel).
    pub(super) fn eyedrop_screen(&mut self, c: &mut Ctx, pick: bool, sx: i32, sy: i32) {
        if !self.set.eyedrop {
            return;
        }
        if !pick {
            self.eyedrop_pick(c, -1.0, -1.0);
            return;
        }
        let col = util::screen_pixel_at(sx, sy);
        self.eyedrop_pick(c, -1.0, -1.0); // ends the eyedropper (Settings comes back), then the colour goes in
        if let Some(col) = col {
            let a = self.set.picker.as_ref().map(|p| p.hsva.3).unwrap_or(1.0);
            let sn = self.snap();
            self.push_undo(sn);
            self.picker_set(c, col.alpha(a), true);
            self.save();
            util::log(&format!("eyedropper (screen): {} at {sx},{sy}", looks::color_text(col)));
        }
    }

    /// The eyedropper's click (window DIPs): the pixel there, from this window's own picture.
    pub(super) fn eyedrop_pick(&mut self, c: &mut Ctx, x: f32, y: f32) -> bool {
        if !self.set.eyedrop {
            return false;
        }
        self.set.eyedrop = false;
        util::eyedrop_hook(HWND(self.hwnd as _), false);
        if let Some((page, _, _)) = self.settings_page {
            let mo = c.ui.theme.motion.clone();
            c.ui.layer(page).opacity.to_comp(1.0, mo.ms(mo.fast), Curve::Out3);
        }
        if x < 0.0 {
            return true; // cancelled
        }
        let hwnd = HWND(self.hwnd as _);
        let s = c.ui.scale;
        // outside the window (the mouse stayed ours, `captures_pointer`): the screen's pixel there, at the user's
        // click; inside: this window's own picture (the page may still be fading out over it)
        if let Some((px, w, h)) = util::grab_pixels(hwnd) {
            let (ix, iy) = (((x * s) as i32).clamp(0, w - 1), ((y * s) as i32).clamp(0, h - 1));
            let i = ((iy * w + ix) * 4) as usize;
            if i + 3 < px.len() {
                let col = Color::rgba(px[i + 2] as f32 / 255.0, px[i + 1] as f32 / 255.0, px[i] as f32 / 255.0, 1.0);
                let a = self.set.picker.as_ref().map(|p| p.hsva.3).unwrap_or(1.0);
                let sn = self.snap();
                self.push_undo(sn);
                self.picker_set(c, col.alpha(a), true);
                self.save();
                util::log(&format!("eyedropper: {} at {x:.0},{y:.0}", looks::color_text(col)));
            }
        }
        true
    }
}

impl LookId {
    /// A built-in look (Custom: Halo).
    pub fn min_builtin(self) -> LookId {
        if self == LookId::Custom { LookId::Halo } else { self }
    }
}

// ------------------------------------------------------------------------------------------------ tests
impl Viewer {
    /// Tests: the eyedropper still waits.
    pub fn t_eyedropping(&self) -> bool {
        self.set.eyedrop
    }
    /// Tests: the Settings rail's rectangle.
    pub fn t_rail_rect(&self, ui: &Ui) -> Option<crate::util::Rect> {
        self.set.extra.iter().find(|(_, a)| *a == SetAct::Nav).map(|(id, _)| ui.n(*id).rect)
    }
    /// Tests: is the colour highlight flashing, and how strongly.
    pub fn t_flash(&self) -> (bool, f32) {
        (self.set.flash.is_some(), if self.set.flash.is_some() { self.set.flash_k } else { 0.0 })
    }
    /// Tests drive the editor through its own events: "swatch0" (Accent's swatch), "pad x y" (the shade square),
    /// "padend", "hue x", "undo", "redo", "close", "search <words>", "page <n>", "hover0" (point at the first colour
    /// row), "ready <i>", "eye x y" (eyedropper click at window DIPs).
    pub fn t_ed(&mut self, c: &mut Ctx, what: &str) -> String {
        let find = |v: &Viewer, a: SetAct| v.set.extra.iter().find(|(_, x)| *x == a).map(|(i, _)| *i);
        let w: Vec<&str> = what.split_whitespace().collect();
        let num = |i: usize| w.get(i).and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.5);
        match w.first().copied().unwrap_or("") {
            "swatch0" => {
                if let Some(id) = find(self, SetAct::EdGroup(0)) {
                    self.settings_event(c, &Ev::Click(id));
                }
            }
            // color <group> <#hex>: that main colour, picked like a person does; part <name> <#hex>: one of "All colors"
            "color" | "part" => {
                let col = looks::parse_color(w.get(2).copied().unwrap_or("")).unwrap_or_default();
                let parts: Vec<&'static str> = if w[0] == "color" { looks::GROUPS[num(1) as usize].2.to_vec() } else { looks::PARTS.iter().filter(|p| Some(&p.0) == w.get(1)).map(|p| p.0).collect() };
                if let Some(k) = looks::GROUPS.iter().position(|g| g.2 == parts) {
                    if let Some(id) = find(self, SetAct::EdGroup(k as u8)) {
                        self.settings_event(c, &Ev::Click(id));
                    }
                }
                if self.set.picker.is_none() {
                    // (its own row isn't built: the look itself is set, the same way)
                    let k = self.mode_key(c.ui);
                    if let Some(mut cl) = CustomLook::from_settings(&self.s) {
                        for p in &parts {
                            cl.set_color(k, p, Some(looks::color_text(col)));
                        }
                        let old = self.s.clone();
                        cl.to_settings(&mut self.s);
                        self.retheme(c, &old);
                    }
                } else {
                    let sn = self.snap();
                    self.push_undo(sn);
                    self.picker_set(c, col, true);
                    self.picker_close(c.ui);
                }
            }
            "pad" => {
                if let Some(id) = find(self, SetAct::PkPad(0)) {
                    self.settings_event(c, &Ev::Pad(id, num(1), num(2)));
                }
            }
            "hue" => {
                if let Some(id) = find(self, SetAct::PkPad(1)) {
                    self.settings_event(c, &Ev::Pad(id, num(1), 0.5));
                }
            }
            "padend" => {
                if let Some(id) = find(self, SetAct::PkPad(0)) {
                    self.settings_event(c, &Ev::PadDone(id));
                }
            }
            "ready" => {
                if let Some(id) = find(self, SetAct::PkReady(num(1) as u8)) {
                    self.settings_event(c, &Ev::Click(id));
                }
            }
            "answer" => {
                if let Some(card) = self.set.import.as_ref().map(|i| i.0) {
                    c.ui.close_dialog();
                    self.import_answer(c, card, num(1) as usize);
                }
            }
            "undo" => self.look_undo(c),
            "redo" => self.look_redo(c),
            "close" => self.picker_close(c.ui),
            "search" => {
                self.set.query = w[1..].join(" ");
                self.rebuild_settings(c.ui);
            }
            "page" => {
                self.set.cur = Page::ALL[(num(1) as usize).min(Page::ALL.len() - 1)];
                self.set.query.clear();
                self.rebuild_settings(c.ui);
            }
            "hover0" | "hover1" => {
                let i = if w[0] == "hover1" { 1 } else { 0 };
                if let Some((r, _)) = self.set.rows.get(i) {
                    let rr = c.ui.n(*r).rect;
                    c.ui.mouse = (rr.cx(), rr.cy());
                    c.ui.mouse_in = true;
                    self.settings_tick(c);
                }
            }
            "eyestart" => {
                if let Some(id) = find(self, SetAct::PkEye) {
                    self.settings_event(c, &Ev::Click(id));
                }
            }
            "eye" => {
                if let Some(id) = find(self, SetAct::PkEye) {
                    self.settings_event(c, &Ev::Click(id));
                }
                self.eyedrop_pick(c, num(1), num(2));
            }
            _ => {}
        }
        let cl = CustomLook::from_settings(&self.s);
        format!(
            "look={} accent={} undo={} redo={} picker={} rows={} found={} flash={}",
            self.s.look,
            cl.as_ref().and_then(|c| c.get("Dark.Accent").map(|s| s.to_string())).unwrap_or_default(),
            self.set.undo.len(),
            self.set.redo.len(),
            self.set.picker.is_some(),
            self.set.rows.len(),
            self.settings_page.as_ref().map(|p| p.2.len()).unwrap_or(0),
            self.set.flash.is_some()
        )
    }
}
