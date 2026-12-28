// The settings store for 2.0 in phase 5: one view of the settings made from TWO files.
//
//   %APPDATA%\FastViewer\settings.ini      1.x's own file. 2.0 reads it in place and writes into it only lines the user
//                                          changed in 2.0, in 1.x's format, with values 1.x can hold. Every other byte
//                                          stays as it is (order, line ends, unknown lines, old lines).
//   %APPDATA%\FastViewer\settings-2.0.ini  2.0's own lines (glow=, bar.*, ...) and 2.0's values 1.x can't hold
//                                          (look=Halo, a Custom look built on Halo, discordMb=10...). Each such value
//                                          carries a "1x.<key>=" line: what 1.x's file said when 2.0 wrote it. If 1.x's
//                                          line has changed since (the user went back to 1.x and changed it there),
//                                          the newer choice wins and 2.0's older value moves to settings-2.0.older.ini.
//
// The app keeps its own parse/text code: `Store::text()` gives it ONE settings text in 1.x's key=value format and
// `Store::save(text)` takes the app's text back and splits it. Only what differs from what the app was given is
// written, so opening 2.0 and closing it again changes no byte of 1.x's files.
use crate::catalog;
use crate::ini::{Doc, read_settled, write_atomic};

/// Tests' control: `set_v1_line` as it was (nothing written to a missing or undecodable 1.x file).
pub static NO_LINE_FALLBACK: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
use crate::look::{self, Custom};
use crate::map::{ToV1, same_for_2, to_v1};
use crate::v1::{self, norm};
use std::path::{Path, PathBuf};

pub const OWN_HEADER: &str = "# FastViewer 2.0's own settings: what FastViewer 1.x can't hold. 1.x keeps its settings in settings.ini next to this file and never reads this one.";
const CUSTOM: &str = "@custom";

#[derive(Clone, Debug)]
pub struct Paths {
    /// 1.x's settings.ini.
    pub v1: PathBuf,
    /// 2.0's own lines: settings-2.0.ini next to it.
    pub own: PathBuf,
    /// Where values 2.0 had to give up go (settings-2.0.older.ini).
    pub older: PathBuf,
    /// The beta's values 2.0 can't tell apart from tests or 2.0's defaults (settings-2.0.beta-choices.ini): 2.0's
    /// first start lists them and the user picks (`Store::beta_choices`, `Store::settle_beta`). Until then 1.x counts.
    pub choices: PathBuf,
    /// A 2.0 beta's settings file (%APPDATA%\FastViewer2\settings.ini), taken in once when `own` doesn't exist yet.
    /// Only read, never changed.
    pub beta: Option<PathBuf>,
}

impl Paths {
    /// The real places.
    pub fn real() -> Paths {
        let app = std::env::var_os("APPDATA").map(PathBuf::from).unwrap_or_default();
        let mut p = Paths::in_folder(&app.join("FastViewer"));
        p.beta = Some(app.join("FastViewer2").join("settings.ini"));
        p
    }
    /// settings.ini, settings-2.0.ini and settings-2.0.older.ini in one folder (tests: a scratch folder).
    pub fn in_folder(dir: &Path) -> Paths {
        Paths {
            v1: dir.join("settings.ini"),
            own: dir.join("settings-2.0.ini"),
            older: dir.join("settings-2.0.older.ini"),
            choices: dir.join("settings-2.0.beta-choices.ini"),
            beta: None,
        }
    }
}

/// Which wins when a 2.0 beta's file is taken in and it disagrees with 1.x on a setting both have.
///
/// The rule (6 Dec decision): a setting changed by hand in the beta wins; one left alone follows the current 1.x;
/// values tests or 2.0's defaults wrote don't count; where they can't be told apart, 2.0's first start lists the
/// differences and lets the user choose instead of guessing. The beta's first-day copy of 1.x's file isn't kept
/// anywhere, so 2.0 can't tell a beta value the user picked from one a test or 2.0's defaults wrote. So, in both
/// policies:
/// - where things were left (catalog::WHERE_LEFT: volume, muted, maximized, bounds, the mini player's size and place,
///   the one-time background notice) always follows 1.x, the app used every day; the beta's value goes to
///   settings-2.0.older.ini;
/// - what 1.x can't hold at all comes from the beta: Halo / Ink / Neutral, a Custom look built on them,
///   2.0-only menu items and mouse actions when 1.x's own part agrees, 2.0's own lines (glow, bar.*);
/// - a value both can hold that differs: see the policy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BetaPolicy {
    /// The default. The beta's value is NOT used: 1.x's counts, and the beta's goes to the choice list
    /// (settings-2.0.beta-choices.ini). 2.0's first start shows it (`Store::beta_choices`); the user ticks the beta
    /// values they really chose (their mouse.double=mini) and `Store::settle_beta` takes those. Nothing is guessed.
    V1First,
    /// 2.0 goes on as the beta left it (except where things were left); 1.x's file is not changed.
    BetaFirst,
}

/// One setting the beta and 1.x disagree on (2.0's first start lists these).
#[derive(Clone, Debug, PartialEq)]
pub struct BetaChoice {
    /// What `settle_beta` takes: the 1.x key ("mouse.double", "soundChoice"), "preload" (with 2.0's preloadOff), or
    /// "@custom" (the whole Custom look).
    pub item: String,
    /// The beta's lines for it.
    pub beta: Vec<(String, String)>,
    /// The lines 2.0 uses now (1.x's).
    pub now: Vec<(String, String)>,
    /// The beta's value is also 2.0's usual value (when the app passed `Settings::default().text()`): likely written
    /// by 2.0's defaults rather than chosen. A hint for the card only; nothing is ticked for the user.
    pub usual_2: bool,
}

const CHOICES_HEADER: &str = "# FastViewer 2.0: settings where the 2.0 beta and FastViewer 1.x disagreed when 2.0 took in the beta's settings. 2.0 asks which to keep; until then 1.x's value counts.";

/// The choice a key belongs to: its group, with 2.0's linked lines (preloadOff) under their 1.x line.
fn item_of(key: &str) -> String {
    let g = group(key);
    linked(g).unwrap_or(g).to_string()
}

/// The lines of a list that belong to a choice.
fn item_lines(list: &[(String, String)], item: &str) -> Vec<(String, String)> {
    list.iter().filter(|(k, _)| item_of(k) == item).cloned().collect()
}

/// Two sets of lines of one choice mean the same to 2.0 (a missing linked line = "0": preload not off).
fn same_lines(item: &str, a: &[(String, String)], b: &[(String, String)]) -> bool {
    if item == CUSTOM {
        let c = |l: &[(String, String)]| Custom::from_entries(l.iter().map(|(k, v)| (k.as_str(), v.as_str())));
        return c(a) == c(b);
    }
    let mut keys: Vec<&str> = a.iter().chain(b.iter()).map(|(k, _)| k.as_str()).collect();
    keys.sort();
    keys.dedup();
    keys.iter().all(|k| {
        let (x, y) = (get(a, k), get(b, k));
        match (x, y) {
            (Some(x), Some(y)) => same_for(k, x, y),
            (None, None) => true,
            (Some(v), None) | (None, Some(v)) => linked(k).is_some() && v == "0",
        }
    })
}

fn group(key: &str) -> &str {
    if look::in_block(key) {
        CUSTOM
    } else if key == "look2" {
        "look"
    } else {
        key
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Class {
    Custom,
    Shared,
    Only2,
}

fn class(g: &str) -> Class {
    if g == CUSTOM {
        Class::Custom
    } else if catalog::shared(g) {
        Class::Shared
    } else {
        Class::Only2
    }
}

fn shadow(g: &str) -> String {
    format!("1x.{g}")
}

/// 2.0-only lines that stand for a value of a 1.x line: they count only while that 1.x line is what it was when 2.0
/// wrote them (preloadOff=1 is "preload off", written to 1.x as preload=1: a later preload=3 chosen in 1.x wins).
fn linked(key: &str) -> Option<&'static str> {
    match key {
        "preloadOff" => Some("preload"),
        _ => None,
    }
}

/// What 1.x's file says for a group, as 1.x reads it (so 1.x saving its own file in its own way doesn't count as
/// a change).
/// It is what 1.x WRITES for that line after reading the file (its value as read, or its default when the line is
/// missing or unreadable): 1.x always writes every option, the mouse lines and its Custom look, so a 1.x file that
/// lacked a line and gets it at 1.x's next save is not a change. "-" = a line 1.x doesn't write (a default shortcut,
/// a menu in its default order).
fn fingerprint(v1doc: &Doc, g: &str) -> String {
    let s = v1::V1::load_doc(v1doc);
    if g == CUSTOM {
        let mut text = format!("{}\n{}\n", s.custom_base, s.custom_name.replace(['\r', '\n'], " "));
        for (k, v) in &s.custom {
            text += &format!("{k}={v}\n");
        }
        return format!("h:{:016x}", fnv(&text));
    }
    match s.written(g) {
        Some(v) => format!("v:{v}"),
        None => "-".into(),
    }
}

fn fnv(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// The app's text as (key, value), last one of a key wins (kept where it was last seen), `look2` taken as `look`.
pub fn parse_app(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut look2 = None;
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else { continue };
        let (k, v) = (k.trim(), v.trim());
        if k.is_empty() {
            continue;
        }
        if k == "look2" {
            look2 = Some(v.to_string());
            continue;
        }
        out.retain(|(a, _)| a != k);
        out.push((k.to_string(), v.to_string()));
    }
    if let Some(l) = look2 {
        match out.iter_mut().find(|(a, _)| a == "look") {
            Some(e) => e.1 = l,
            None => out.push(("look".into(), l)),
        }
    }
    out
}

fn get<'a>(list: &'a [(String, String)], k: &str) -> Option<&'a str> {
    list.iter().rev().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
}

/// The one view 2.0 gets: 1.x's lines (with the usual values for lines 1.x's file lacks), where 2.0's valid values
/// replace them, plus 2.0's own lines. Also returns the groups whose 2.0 value is out of date.
fn merge(v1doc: &Doc, own: &Doc) -> (Vec<(String, String)>, Vec<String>) {
    let own_e: Vec<(String, String)> = own.entries().into_iter().filter(|(k, _)| !k.starts_with("1x.")).collect();
    let mut over: Vec<String> = Vec::new();
    let mut stale: Vec<String> = Vec::new();
    // an empty 1.x file (1.x is writing it right now, or it was emptied) says nothing about the user's choices
    let trust = !v1doc.is_empty();
    for (k, _) in &own_e {
        let g = group(k).to_string();
        if over.contains(&g) || stale.contains(&g) {
            continue;
        }
        let basis = match (class(&g), linked(&g)) {
            (Class::Only2, Some(l)) => l,
            (Class::Only2, None) => continue,
            _ => g.as_str(),
        };
        let valid = !trust || own.get(&shadow(&g)).map(|fp| fp == fingerprint(v1doc, basis)).unwrap_or(false);
        if valid {
            if class(&g) != Class::Only2 {
                over.push(g);
            }
        } else {
            stale.push(g);
        }
    }
    let mut out: Vec<(String, String)> = Vec::new();
    for (k, v) in v1doc.entries() {
        if !over.contains(&group(&k).to_string()) {
            out.push((k, v));
        }
    }
    // the usual 1.x values for lines an older 1.x file doesn't have (so 2.0 means what 1.x means)
    for (k, d) in v1::OPTIONS.iter() {
        if !out.iter().any(|(a, _)| a == k) && !over.iter().any(|g| g == k) {
            // (1.19 and older had filter= / music= where show= is now: what 1.x makes of them, not the usual value: B5)
            let old = (*k == "show" && trust).then(|| v1::V1::load_doc(v1doc).written("show")).flatten();
            if let Some(v) = old {
                out.push((k.to_string(), v));
                continue;
            }
            out.push((k.to_string(), d.to_string()));
        }
    }
    for (b, d) in v1::MOUSE_BUTTONS.iter().zip(v1::MOUSE_DEFAULTS) {
        let k = format!("mouse.{b}");
        if !out.iter().any(|(a, _)| *a == k) && !over.contains(&k) {
            out.push((k, d.to_string()));
        }
    }
    for (k, v) in own_e {
        let g = group(&k).to_string();
        if (class(&g) == Class::Only2 && !stale.contains(&g)) || over.contains(&g) {
            out.push((k, v));
        }
    }
    (out, stale)
}

fn file_stamp(p: &Path) -> Option<(std::time::SystemTime, u64)> {
    let m = std::fs::metadata(p).ok()?;
    Some((m.modified().ok()?, m.len()))
}

/// What a save did (for 2.0's log and the tests).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Saved {
    /// Lines written into 1.x's file ("key=value", or "-key" for a line removed).
    pub v1_lines: Vec<String>,
    /// Lines written into 2.0's own file (same notation; shadows left out).
    pub own_lines: Vec<String>,
    pub v1_written: bool,
    pub own_written: bool,
    /// The files hold something the app's text doesn't (1.x or another window saved since the app last read them):
    /// the app should reload (changed_on_disk() says so too).
    pub reload: bool,
}

pub struct Store {
    pub paths: Paths,
    seen: Vec<(String, String)>,
    stamps: (Option<(std::time::SystemTime, u64)>, Option<(std::time::SystemTime, u64)>),
    /// The files changed under the app's last text (see Saved::reload).
    dirty: bool,
    /// What happened (taken in from a beta, values that went out of date...): for 2.0's log.
    pub log: Vec<String>,
    /// The files could be read the last time the store looked (false: 2.0 holds no settings from them, so it must not
    /// save until a later reload works).
    pub loaded: bool,
    /// This open took a 2.0 beta's settings in (the app then takes the beta's lists in too: lists::take_in_beta).
    pub took_in_beta: bool,
}

impl Store {
    /// Opens the settings (BetaPolicy::V1First for a beta file not taken in yet).
    pub fn open(paths: Paths) -> Store {
        Store::open_with(paths, BetaPolicy::V1First)
    }

    pub fn open_with(paths: Paths, policy: BetaPolicy) -> Store {
        let mut st = Store { paths, seen: Vec::new(), stamps: (None, None), dirty: false, log: Vec::new(), loaded: false, took_in_beta: false };
        if !st.paths.own.exists() {
            if let Some(b) = st.paths.beta.clone().filter(|b| b.exists()) {
                if !st.paths.v1.exists() {
                    // no FastViewer 1.x on this PC (a friend who only ever had the beta): there is nothing to follow
                    // or to ask about, so 2.0 goes on exactly as the beta left it, where things were left included.
                    // The beta's text is saved as if the user had set it in 2.0: 1.x's lines go into a new
                    // settings.ini in 1.x's format, the rest into settings-2.0.ini.
                    match Doc::read(&b) {
                        Ok(beta) => {
                            let text: String = beta.lines().map(|l| format!("{l}\r\n")).collect();
                            st.reload();
                            let own_header = write_atomic(&st.paths.own, format!("{OWN_HEADER}\r\n").as_bytes());
                            match own_header.and_then(|_| st.save(&text)) {
                                Ok(sv) => {
                                    st.took_in_beta = true;
                                    st.log.push(format!("no FastViewer 1.x settings here: took the 2.0 beta's settings from {} as they were ({} lines for 1.x's file, {} of 2.0's own)", b.display(), sv.v1_lines.len(), sv.own_lines.len()));
                                }
                                Err(e) => st.log.push(format!("couldn't take the beta's settings in: {e}")),
                            }
                        }
                        Err(e) => st.log.push(format!("couldn't read the beta's settings ({}): {e}", b.display())),
                    }
                    return st.reloaded();
                }
                match (Doc::read(&b), read_settled(&st.paths.v1)) {
                    (Ok(beta), Ok(v1doc)) => {
                        let (own, left, ask) = import_beta(&v1doc, &beta, policy, &mut st.log);
                        // the choice list first: settings-2.0.ini existing means "taken in", so a failure in
                        // between only takes the beta in again at the next start
                        if !ask.is_empty() {
                            if let Err(e) = write_atomic(&st.paths.choices, format!("{CHOICES_HEADER}\r\n{ask}").as_bytes()) {
                                st.log.push(format!("couldn't write {}: {e}", st.paths.choices.display()));
                                return st.reloaded();
                            }
                        }
                        match write_atomic(&st.paths.own, &own.bytes()) {
                            Ok(()) => {
                                st.took_in_beta = true;
                                st.log.push(format!("took in the 2.0 beta's settings from {} ({:?})", b.display(), policy));
                                if !left.is_empty() {
                                    let text = format!("# {} (the 2.0 beta's value; where things were left follows 1.x)\r\n{left}", now_text());
                                    st.keep_older(&text);
                                }
                            }
                            Err(e) => st.log.push(format!("couldn't write {}: {e}", st.paths.own.display())),
                        }
                    }
                    (Err(e), _) | (_, Err(e)) => st.log.push(format!("couldn't read the beta's or 1.x's settings ({}): {e}", b.display())),
                }
            }
        }
        st.reloaded()
    }

    fn reloaded(mut self) -> Store {
        self.reload();
        self
    }

    /// The settings the 2.0 beta and 1.x disagree on, not chosen yet (empty when there was no beta, or once
    /// `settle_beta` ran). 2.0's first start shows them as a card: each with the beta's value and the one in use now
    /// (1.x's), nothing ticked. `usual_2`: the app's `Settings::default().text()`, to mark values that are just 2.0's
    /// usual ones (None: no marks). A choice whose two values have become the same (the user set it since) is left out.
    pub fn beta_choices(&self, usual_2: Option<&str>) -> Vec<BetaChoice> {
        let Ok(doc) = read_settled(&self.paths.choices) else { return Vec::new() };
        let entries = doc.entries();
        let usual = usual_2.map(parse_app);
        let mut out: Vec<BetaChoice> = Vec::new();
        for (k, _) in &entries {
            let item = item_of(k);
            if out.iter().any(|c| c.item == item) {
                continue;
            }
            let beta = item_lines(&entries, &item);
            let now = item_lines(&self.seen, &item);
            if same_lines(&item, &beta, &now) {
                continue;
            }
            let usual_2 = usual.as_ref().map(|u| same_lines(&item, &beta, &item_lines(u, &item))).unwrap_or(false);
            out.push(BetaChoice { item, beta, now, usual_2 });
        }
        out
    }

    /// The user's answer to the choice card: the beta values of `take` (BetaChoice::item) count in 2.0 from now on,
    /// every other choice keeps 1.x's value (the beta's goes to settings-2.0.older.ini). The list is then done and
    /// isn't asked again. 1.x's file is not changed: a taken value is kept in settings-2.0.ini with its "1x." line,
    /// so a newer choice made in 1.x still wins later, like any 2.0 value. Returns the app's new settings text.
    /// Call it before the app has unsaved changes (at start, or after a save).
    pub fn settle_beta(&mut self, take: &[&str]) -> std::io::Result<String> {
        let doc = read_settled(&self.paths.choices)?;
        let entries = doc.entries();
        if entries.is_empty() {
            return Ok(self.reload());
        }
        let v1doc = read_settled(&self.paths.v1)?;
        let own_read = read_settled(&self.paths.own)?;
        let mut own = if own_read.is_empty() { Doc::parse(format!("{OWN_HEADER}\r\n").as_bytes()) } else { own_read };
        let mut kept = String::new();
        let mut done: Vec<String> = Vec::new();
        for (k, _) in &entries {
            let item = item_of(k);
            if done.contains(&item) {
                continue;
            }
            done.push(item.clone());
            let lines = item_lines(&entries, &item);
            if !take.contains(&item.as_str()) {
                kept += &look::lines_text(&lines);
                self.log.push(format!("beta's {item} not taken: 1.x's value counts (the user's choice)"));
                continue;
            }
            if item == CUSTOM {
                if let Some(c) = Custom::from_entries(lines.iter().map(|(k, v)| (k.as_str(), v.as_str()))) {
                    own.replace_block(look::in_block, &c.lines());
                    own.set(&shadow(CUSTOM), &fingerprint(&v1doc, CUSTOM));
                }
            } else {
                for (k, v) in &lines {
                    own.set(k, v);
                    own.set(&shadow(k), &fingerprint(&v1doc, linked(k).unwrap_or(k.as_str())));
                }
            }
            self.log.push(format!("beta's {item} taken for 2.0 (the user's choice)"));
        }
        write_atomic(&self.paths.own, &own.bytes())?;
        write_atomic(&self.paths.choices, format!("{CHOICES_HEADER}\r\n# {}: chosen ({})\r\n", now_text(), take.join(", ")).as_bytes())?;
        if !kept.is_empty() {
            self.keep_older(&format!("# {} (the 2.0 beta's value; the user kept 1.x's)\r\n{kept}", now_text()));
        }
        Ok(self.reload())
    }

    /// Reads both files again (another window or 1.x may have saved); returns the text for the app.
    pub fn reload(&mut self) -> String {
        let (v1doc, mut own) = match (read_settled(&self.paths.v1), read_settled(&self.paths.own)) {
            (Ok(a), Ok(b)) => (a, b),
            (Err(e), _) | (_, Err(e)) => {
                // never take a failed read for "no settings": keep what the app has
                self.log.push(format!("couldn't read the settings: {e} (kept the ones in use)"));
                return self.text();
            }
        };
        self.loaded = true;
        let (merged, stale) = merge(&v1doc, &own);
        if !stale.is_empty() {
            let older = self.retire(&mut own, &stale, "1.x changed it after 2.0 did, so 1.x's newer choice counts");
            match write_atomic(&self.paths.own, &own.bytes()) {
                Ok(()) => self.keep_older(&older),
                Err(e) => self.log.push(format!("couldn't write {}: {e}", self.paths.own.display())),
            }
        }
        self.seen = merged;
        self.stamps = (file_stamp(&self.paths.v1), file_stamp(&self.paths.own));
        self.dirty = false;
        self.text()
    }

    /// True when either file changed since the app's settings text was made (1.x or another window saved): reload.
    pub fn changed_on_disk(&self) -> bool {
        self.dirty || (file_stamp(&self.paths.v1), file_stamp(&self.paths.own)) != self.stamps
    }

    /// The settings as one text in 1.x's format, for 2.0's Settings::parse.
    pub fn text(&self) -> String {
        self.seen.iter().map(|(k, v)| format!("{k}={v}\r\n")).collect()
    }

    pub fn entries(&self) -> &[(String, String)] {
        &self.seen
    }

    /// Writes one line straight into 1.x's settings.ini, for lines a NEWER 1.x reads that 1.32.1 doesn't know (the
    /// bridge release's `wentBackFrom=2.0.0` before "Go back to 1.x", FastViewer2-system HANDOFF). Only that line
    /// changes; 1.32.1 would drop it at its next save, 1.33 keeps it. Not part of the app's settings text.
    pub fn write_v1_line(&mut self, key: &str, value: &str) -> std::io::Result<bool> {
        Ok(matches!(self.set_v1_line(key, Some(value))?, Some((_, true))))
    }

    /// Sets (`Some`) or removes (`None`) one line of 1.x's settings.ini; every other byte stays (phase 5 review:
    /// "Go back" rewrote the whole file). Returns the old value and whether the file changed; `None` when 1.x's
    /// file can't be kept byte for byte (then nothing is written). A missing file is an error (nothing written).
    pub fn set_v1_line(&mut self, key: &str, value: Option<&str>) -> std::io::Result<Option<(Option<String>, bool)>> {
        // (20 Dec 2026: with no settings.ini, or one that can't be decoded and written back byte for byte, the line
        // was not written at all: after "Go back" 1.33 offered the same 2.0 again at once. Now a missing file is
        // made with just this line, and an undecodable one gets the line added at its end, every byte before it
        // untouched (1.x takes the last one of a key's lines).)
        let mut v1doc = match read_settled(&self.paths.v1) {
            Ok(d) => d,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && value.is_some() && !NO_LINE_FALLBACK.load(std::sync::atomic::Ordering::Relaxed) => {
                if let Some(d) = self.paths.v1.parent() {
                    std::fs::create_dir_all(d)?;
                }
                write_atomic(&self.paths.v1, format!("{key}={}\r\n", value.unwrap_or_default()).as_bytes())?;
                self.stamps.0 = file_stamp(&self.paths.v1);
                return Ok(Some((None, true)));
            }
            Err(e) => return Err(e),
        };
        if !v1doc.lossless {
            let Some(v) = value.filter(|_| !NO_LINE_FALLBACK.load(std::sync::atomic::Ordering::Relaxed)) else { return Ok(None) };
            let mut bytes = std::fs::read(&self.paths.v1)?;
            let line = format!("\r\n{key}={v}\r\n");
            if bytes.starts_with(&[0xFF, 0xFE]) {
                bytes.truncate(bytes.len() - (bytes.len() % 2));
                bytes.extend(line.encode_utf16().flat_map(|u| u.to_le_bytes()));
            } else if bytes.starts_with(&[0xFE, 0xFF]) {
                bytes.truncate(bytes.len() - (bytes.len() % 2));
                bytes.extend(line.encode_utf16().flat_map(|u| u.to_be_bytes()));
            } else {
                bytes.extend(line.as_bytes());
            }
            write_atomic(&self.paths.v1, &bytes)?;
            self.stamps.0 = file_stamp(&self.paths.v1);
            return Ok(Some((v1doc.get(key), true)));
        }
        let old = v1doc.get(key);
        let changed = match value {
            Some(v) => v1doc.set(key, v),
            None => v1doc.remove(key),
        };
        if changed {
            write_atomic(&self.paths.v1, &v1doc.bytes())?;
            self.stamps.0 = file_stamp(&self.paths.v1);
        }
        Ok(Some((old, changed)))
    }

    /// Moves 2.0's out-of-date values of these groups to settings-2.0.older.ini.
    fn retire(&mut self, own: &mut Doc, groups: &[String], why: &str) -> String {
        let mut moved = Vec::new();
        for g in groups {
            for (k, v) in own.entries() {
                if group(&k) == g || k == shadow(g) {
                    moved.push(format!("{k}={v}"));
                }
            }
            if g == CUSTOM {
                own.remove_where(look::in_block);
            } else {
                own.remove(g);
            }
            own.remove(&shadow(g));
            self.log.push(format!("2.0's value for {g} retired: {why}"));
        }
        if moved.is_empty() {
            return String::new();
        }
        let mut text = format!("# {} ({why})\r\n", now_text());
        for l in moved {
            text += &l;
            text += "\r\n";
        }
        text
    }

    /// Appends retired values to settings-2.0.older.ini (after they really left settings-2.0.ini).
    fn keep_older(&mut self, text: &str) {
        if text.is_empty() {
            return;
        }
        let mut text = text.to_string();
        if !self.paths.older.exists() {
            text = "# FastViewer 2.0 values that no longer count (a newer choice made in FastViewer 1.x replaced them, or 1.x's value was kept over a 2.0 beta's): kept, never read.\r\n".to_string() + &text;
        }
        use std::io::Write;
        let ok = std::fs::OpenOptions::new().create(true).append(true).open(&self.paths.older).and_then(|mut f| f.write_all(text.as_bytes()));
        if let Err(e) = ok {
            self.log.push(format!("couldn't keep the old values in {}: {e}", self.paths.older.display()));
        }
    }

    /// Takes the app's whole settings text and writes what changed since the app got its text: 1.x's lines into
    /// 1.x's file (only lines whose meaning changed), the rest into 2.0's own file.
    pub fn save(&mut self, app_text: &str) -> std::io::Result<Saved> {
        let app = parse_app(app_text);
        let seen = self.seen.clone();
        let was_changed = self.changed_on_disk();
        // a failed read is an error, never "no settings" (nothing is written then)
        let mut v1doc = read_settled(&self.paths.v1)?;
        let v1_before = v1doc.bytes();
        let own_read = read_settled(&self.paths.own)?;
        let own_existed = !own_read.is_empty();
        let mut own = if own_existed { own_read } else { Doc::parse(format!("{OWN_HEADER}\r\n").as_bytes()) };
        let own_before = own.bytes();
        // a 1.x file 2.0 can't write back byte for byte (not plain text in its encoding): 2.0 keeps its changes to
        // 1.x's lines in its own file instead (as values 1.x can't hold), so nothing is lost or half-written
        let frozen = !v1doc.lossless;
        // 1.x may have saved since the app got its text: its newer choices win over 2.0's old ones
        let (_, stale) = merge(&v1doc, &own);
        let mut older = String::new();
        if !stale.is_empty() {
            older = self.retire(&mut own, &stale, "1.x changed it after 2.0 did, so 1.x's newer choice counts");
        }
        let mut out = Saved::default();
        let mut groups: Vec<String> = Vec::new();
        for (k, _) in app.iter().chain(seen.iter()) {
            let g = group(k).to_string();
            if !groups.contains(&g) {
                groups.push(g);
            }
        }
        for g in &groups {
            match class(g) {
                Class::Only2 => {
                    let (a, s) = (get(&app, g), get(&seen, g));
                    if a == s {
                        continue;
                    }
                    match a {
                        Some(v) => {
                            if own.set(g, v) {
                                out.own_lines.push(format!("{g}={v}"));
                            }
                        }
                        None => {
                            if own.remove(g) {
                                out.own_lines.push(format!("-{g}"));
                            }
                        }
                    }
                }
                Class::Shared => {
                    let (a, s) = (get(&app, g), get(&seen, g));
                    let changed = match (a, s) {
                        (Some(a), Some(s)) => !same_for(g, a, s),
                        (None, None) => false,
                        (Some(_), None) => true,
                        // no line = 1.x's default: the menus, hidden buttons, and a shortcut set back to its keys
                        (None, Some(_)) => matches!(g.as_str(), "hide" | "topMenu" | "videoMenu") || g.starts_with("key."),
                    };
                    if !changed {
                        continue;
                    }
                    let av = a.unwrap_or("");
                    let m = match a {
                        None if g == "hide" => ToV1::Same(String::new()),
                        None => ToV1::Remove,
                        Some(v) => to_v1(g, v),
                    };
                    let m = match m {
                        ToV1::Same(_) | ToV1::Nearest(_) if frozen => ToV1::Keep,
                        ToV1::Remove | ToV1::RemoveNearest if frozen => {
                            self.log.push(format!("{g}: 1.x's settings.ini can't be written (not plain text): left as it is"));
                            continue;
                        }
                        m => m,
                    };
                    self.apply(&mut v1doc, &mut own, g, av, m, &mut out);
                }
                Class::Custom => {
                    let a = Custom::from_entries(app.iter().filter(|(k, _)| look::in_block(k)).map(|(k, v)| (k.as_str(), v.as_str())));
                    let s = Custom::from_entries(seen.iter().filter(|(k, _)| look::in_block(k)).map(|(k, v)| (k.as_str(), v.as_str())));
                    if a == s {
                        continue;
                    }
                    let Some(a) = a else {
                        // the app dropped its Custom look lines: 2.0's own copy goes, 1.x keeps its look
                        if own.remove_where(look::in_block) | own.remove(&shadow(CUSTOM)) {
                            out.own_lines.push("-customBase/customName/custom.*".into());
                        }
                        continue;
                    };
                    let v1_now = Custom::from_entries(v1doc.entries().iter().filter(|(k, _)| look::in_block(k)).map(|(k, v)| (k.as_str(), v.as_str())));
                    match a.for_v1().filter(|_| !frozen) {
                        Some(c1) => {
                            let same_1x = v1_now.as_ref().map(|n| n.same_in_v1(&c1)).unwrap_or(false);
                            if !same_1x && v1doc.replace_block(look::in_block, &c1.lines()) {
                                out.v1_lines.push(format!("Custom look {} on {} ({} parts)", c1.name, c1.base, c1.parts.len()));
                            }
                            if c1 == a {
                                if own.remove_where(look::in_block) | own.remove(&shadow(CUSTOM)) {
                                    out.own_lines.push("-customBase/customName/custom.*".into());
                                }
                            } else {
                                own.replace_block(look::in_block, &a.lines());
                                own.set(&shadow(CUSTOM), &fingerprint(&v1doc, CUSTOM));
                                out.own_lines.push(format!("Custom look {} on {} ({} parts, 2.0's)", a.name, a.base, a.parts.len()));
                            }
                        }
                        None => {
                            own.replace_block(look::in_block, &a.lines());
                            own.set(&shadow(CUSTOM), &fingerprint(&v1doc, CUSTOM));
                            out.own_lines.push(format!("Custom look {} on {} ({} parts, 2.0's)", a.name, a.base, a.parts.len()));
                        }
                    }
                }
            }
        }
        // 2.0-only lines that stand for a 1.x value: note what 1.x's line says now (2.0's own change of it included)
        for (k, _) in own.entries() {
            if let Some(l) = linked(&k) {
                own.set(&shadow(&k), &fingerprint(&v1doc, l));
            }
        }
        let v1_after = v1doc.bytes();
        if v1_after != v1_before && !frozen {
            write_atomic(&self.paths.v1, &v1_after)?;
            out.v1_written = true;
        }
        let own_after = own.bytes();
        if own_after != own_before || (!own_existed && !older.is_empty()) {
            write_atomic(&self.paths.own, &own_after)?;
            out.own_written = true;
        }
        self.keep_older(&older);
        // the app's text is what the app holds: the next save compares with it (not with the files, which may hold
        // 1.x's newer choices the app hasn't seen yet: those must not be undone)
        self.seen = app;
        self.stamps = (file_stamp(&self.paths.v1), file_stamp(&self.paths.own));
        self.dirty = was_changed || !stale.is_empty();
        out.reload = self.dirty;
        Ok(out)
    }

    fn apply(&mut self, v1doc: &mut Doc, own: &mut Doc, g: &str, av: &str, m: ToV1, out: &mut Saved) {
        let means = |d: &Doc, s: &str| -> bool {
            match d.get(g) {
                Some(cur) => norm(g, &cur).is_some() && norm(g, &cur) == norm(g, s),
                None => v1::OPTIONS.iter().find(|(k, _)| *k == g).map(|(_, dflt)| norm(g, s).as_deref() == Some(*dflt)).unwrap_or(false),
            }
        };
        let set_v1 = |d: &mut Doc, s: &str, out: &mut Saved| {
            if !means(d, s) && d.set(g, s) {
                out.v1_lines.push(format!("{g}={s}"));
            }
        };
        match m {
            ToV1::Same(s) => {
                set_v1(v1doc, &s, out);
                if own.remove(g) | own.remove(&shadow(g)) {
                    out.own_lines.push(format!("-{g}"));
                }
            }
            ToV1::Nearest(s) => {
                set_v1(v1doc, &s, out);
                if own.set(g, av) {
                    out.own_lines.push(format!("{g}={av}"));
                }
                own.set(&shadow(g), &fingerprint(v1doc, g));
            }
            ToV1::Keep => {
                if own.set(g, av) {
                    out.own_lines.push(format!("{g}={av}"));
                }
                own.set(&shadow(g), &fingerprint(v1doc, g));
            }
            ToV1::Remove => {
                if v1doc.remove(g) {
                    out.v1_lines.push(format!("-{g}"));
                }
                if own.remove(g) | own.remove(&shadow(g)) {
                    out.own_lines.push(format!("-{g}"));
                }
            }
            ToV1::RemoveNearest => {
                if v1doc.remove(g) {
                    out.v1_lines.push(format!("-{g}"));
                }
                if own.set(g, av) {
                    out.own_lines.push(format!("{g}={av}"));
                }
                own.set(&shadow(g), &fingerprint(v1doc, g));
            }
        }
    }
}

/// Same setting for 2.0 (its own formatting differences don't count).
fn same_for(g: &str, a: &str, s: &str) -> bool {
    if matches!(g, "look" | "customBase") {
        return a.eq_ignore_ascii_case(s);
    }
    same_for_2(g, a, s)
}


/// A beta's settings file as 2.0's own file (see BetaPolicy for the rules).
/// Returns (2.0's own file, the beta's "where things were left" lines for settings-2.0.older.ini, the lines for the
/// choice list settings-2.0.beta-choices.ini).
fn import_beta(v1doc: &Doc, beta: &Doc, policy: BetaPolicy, log: &mut Vec<String>) -> (Doc, String, String) {
    let mut left = String::new();
    let mut ask = String::new();
    let entries = parse_app(&beta.lines().map(|l| format!("{l}\r\n")).collect::<String>());
    let mut own = Doc::parse(format!("{OWN_HEADER}\r\n").as_bytes());
    let (v1view, _) = merge(v1doc, &Doc::default());
    let mut done: Vec<String> = Vec::new();
    for (k, v) in &entries {
        let g = group(k).to_string();
        if done.contains(&g) {
            continue;
        }
        done.push(g.clone());
        match class(&g) {
            Class::Only2 => {
                // a line that stands for a 1.x value (preloadOff) goes with that line, below
                if linked(&g).is_some() {
                    continue;
                }
                own.set(&g, get(&entries, &g).unwrap_or(v));
            }
            Class::Shared => {
                // lines 2.0 doesn't use (later phases, 1.x only, old lines) are 1.x's alone
                if !matches!(catalog::find(&g).map(|e| e.fate), Some(catalog::Fate::Same | catalog::Fate::Mapped)) {
                    continue;
                }
                let bv = get(&entries, &g).unwrap_or(v);
                let cur = get(&v1view, &g);
                // the beta's lines for this setting: the line itself and 2.0's lines standing for it (preloadOff)
                let lines = item_lines(&entries, &g);
                let now = item_lines(&v1view, &g);
                if same_lines(&g, &lines, &now) {
                    continue;
                }
                let text: String = lines.iter().map(|(k, v)| format!("{k}={v}\r\n")).collect();
                if catalog::WHERE_LEFT.contains(&g.as_str()) {
                    log.push(format!("beta's {g}={bv} not taken: where things were left follows 1.x ({})", cur.unwrap_or("nothing")));
                    left += &text;
                    continue;
                }
                // a value 1.x can't hold, while 1.x's own part of it agrees: only 2.0 can have set it, and 1.x has no
                // other opinion on it (a menu with 2.0's items, a 2.0-only mouse action, discordMb=10)
                let off = lines.iter().any(|(k, x)| linked(k).is_some() && x != "0");
                let only_2 = !off
                    && match to_v1(&g, bv) {
                        ToV1::Keep => true,
                        ToV1::Nearest(s) => cur.map(|c| same_for(&g, &s, c)).unwrap_or(false),
                        ToV1::RemoveNearest => v1doc.get(&g).is_none(),
                        ToV1::Same(_) | ToV1::Remove => false,
                    };
                if policy == BetaPolicy::V1First && !only_2 {
                    log.push(format!("beta's {g}={bv} asked about (1.x has {}; until the user chooses 1.x's counts)", cur.unwrap_or("nothing")));
                    ask += &text;
                    continue;
                }
                for (k, x) in &lines {
                    own.set(k, x);
                    own.set(&shadow(k), &fingerprint(v1doc, &g));
                }
                log.push(format!("beta's {g}={bv} kept for 2.0 (1.x has {})", cur.unwrap_or("nothing")));
            }
            Class::Custom => {
                let b = Custom::from_entries(entries.iter().filter(|(k, _)| look::in_block(k)).map(|(k, v)| (k.as_str(), v.as_str())));
                let n = Custom::from_entries(v1view.iter().filter(|(k, _)| look::in_block(k)).map(|(k, v)| (k.as_str(), v.as_str())));
                let Some(b) = b else { continue };
                let b1 = b.for_v1();
                let same = n.as_ref().map(|n| b1.as_ref() == Some(&b) && n.same_in_v1(&b)).unwrap_or(false);
                if same {
                    continue;
                }
                // built on Halo / Ink / Neutral: 1.x can't show it, it's the beta's look,
                // taken byte for byte. Built on a 1.x look: 2.0's extra parts alone (1.x's part the same) are taken,
                // other differences are asked about.
                let only_2 = match &b1 {
                    None => true,
                    Some(c1) => c1 != &b && n.as_ref().map(|n| n.same_in_v1(c1)).unwrap_or(false),
                };
                if policy == BetaPolicy::V1First && !only_2 {
                    log.push(format!("beta's Custom look {} on {} asked about (1.x has its own)", b.name, b.base));
                    ask += &look::lines_text(&b.lines());
                    continue;
                }
                own.replace_block(look::in_block, &b.lines());
                own.set(&shadow(CUSTOM), &fingerprint(v1doc, CUSTOM));
                log.push(format!("beta's Custom look {} on {} kept for 2.0", b.name, b.base));
            }
        }
    }
    (own, left, ask)
}

/// "2026-12-06 21:05 UTC" without a date library.
fn now_text() -> String {
    let s = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
    let (days, rem) = (s.div_euclid(86400), s.rem_euclid(86400));
    // civil from days (Howard Hinnant)
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02} {:02}:{:02} UTC", rem / 3600, rem % 3600 / 60)
}
