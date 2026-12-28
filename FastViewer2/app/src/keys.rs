// Keys (phase 4a): every action with two keys each, 1.x's ids, defaults and settings lines (SPEC-1x-4a.md section 1).
//   key.<action>=<key 1>|<key 2>     only for actions that differ from their defaults; an empty value = no keys
// A key is written as 1.x writes it: "Ctrl+", "Shift+", "Alt+" (in that order) and the WPF name of the key
// (OemComma, PageDown, D0, NumPad0 ...), so a 1.x settings file carries over and stays readable by 1.x.
use crate::settings::Settings;
use windows::Win32::UI::Input::KeyboardAndMouse::{MAPVK_VK_TO_CHAR, MapVirtualKeyW};

pub const CTRL: u8 = 1;
pub const SHIFT: u8 = 2;
pub const ALT: u8 = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Combo {
    pub vk: u16,
    pub mods: u8,
}

pub struct ActionDef {
    pub id: &'static str,
    /// English (a constant can't call fvlang): `label()` gives it in the language in use.
    pub label_en: &'static str,
    pub d1: &'static str,
    pub d2: &'static str,
    pub icon: char,
    /// 2.0 can do it already (the rest come with the editor and captions: their lines are kept, they are not listed).
    pub built: bool,
}
impl ActionDef {
    pub fn label(&self) -> &'static str {
        fvlang::tr_from(&["action."], self.label_en)
    }
}

const fn a(id: &'static str, label: &'static str, d1: &'static str, d2: &'static str, icon: char) -> ActionDef {
    ActionDef { id, label_en: label, d1, d2, icon, built: true }
}
const fn later(id: &'static str, label: &'static str, d1: &'static str, d2: &'static str, icon: char) -> ActionDef {
    ActionDef { id, label_en: label, d1, d2, icon, built: false }
}

/// 1.x's actions in its Settings > Keyboard order (then 2.0's own).
pub const ACTIONS: &[ActionDef] = &[
    a("next", "Next file", "Right", "PageDown", '\u{E76C}'),
    a("previous", "Previous file", "Left", "PageUp", '\u{E76B}'),
    a("first", "First file", "Home", "", '\u{F1A1}'),
    a("last", "Last file", "End", "", '\u{F1A2}'),
    a("shuffle", "Shuffle on/off", "X", "", '\u{E8B1}'),
    a("grid", "All files", "G", "", '\u{E8A9}'),
    a("strip", "Thumbnail strip on/off", "", "", '\u{F1B3}'),
    a("play", "Play / pause", "Space", "K", '\u{E768}'),
    a("skipBack", "Skip back", "J", "", '\u{E892}'),
    a("skipForward", "Skip forward", "L", "", '\u{E893}'),
    a("back5", "Back 5 seconds", "Shift+Left", "", '\u{F1A3}'),
    a("forward5", "Forward 5 seconds", "Shift+Right", "", '\u{F1A4}'),
    a("frameBack", "Previous frame", "OemComma", "", '\u{F1A5}'),
    a("frameForward", "Next frame", "OemPeriod", "", '\u{F1A6}'),
    a("loopA", "Loop from here (A)", "OemOpenBrackets", "", '\u{F1A7}'),
    a("loopB", "Loop until here (B)", "OemCloseBrackets", "", '\u{F1A8}'),
    a("loopStop", "Stop A-B loop", "OemPipe", "OemBackslash", '\u{F1A9}'),
    a("repeat", "Repeat video on/off", "R", "", '\u{E8EE}'),
    a("stats", "Playback stats on/off", "Ctrl+Shift+P", "", '\u{F1B2}'),
    a("volumeUp", "Volume up", "Up", "", '\u{F1AB}'),
    a("volumeDown", "Volume down", "Down", "", '\u{F1AC}'),
    a("mute", "Mute", "M", "", '\u{F1AD}'),
    a("speedDown", "Slower", "", "", '\u{F1AF}'),
    a("speedUp", "Faster", "", "", '\u{F1B0}'),
    a("speedNormal", "Normal speed", "", "", '\u{F1B1}'),
    a("trim", "Trim", "Ctrl+T", "", '\u{E8C6}'),
    a("crop", "Crop", "C", "", '\u{E7A8}'),
    a("saveFrame", "Save frame", "", "", '\u{E722}'),
    a("copyFrame", "Copy frame", "Ctrl+Shift+C", "", '\u{F1B4}'),
    a("compatible", "Make compatible copy", "", "", '\u{E895}'),
    a("changeCover", "Change cover (MP3)", "", "", '\u{E8D6}'),
    a("subtitles", "Subtitles on/off", "S", "", '\u{E7F0}'),
    a("autoCaptions", "Make captions automatically", "", "", '\u{E720}'),
    a("burnCaptions", "Save a copy with subtitles", "", "", '\u{E792}'),
    a("editSubs", "Edit subtitles", "Ctrl+E", "", '\u{E70F}'),
    a("subsPrev", "Previous subtitle line", "Ctrl+Left", "", '\u{F1F8}'),
    a("subsNext", "Next subtitle line", "Ctrl+Right", "", '\u{F1F9}'),
    a("subsEarlier", "Subtitles earlier", "Z", "", '\u{E7F0}'),
    a("subsLater", "Subtitles later", "Shift+Z", "", '\u{E7F0}'),
    a("words", "My words (saved subtitle words)", "W", "", '\u{E82D}'),
    a("toJpg", "Convert to JPG", "", "", '\u{E8AB}'),
    a("toPng", "Convert to PNG", "", "", '\u{E8AB}'),
    a("rotate", "Rotate right", "Ctrl+R", "", '\u{E7AD}'),
    a("rotateLeft", "Rotate left", "Ctrl+Shift+R", "", '\u{F1A0}'),
    a("saveRotation", "Save rotation to file", "", "", '\u{F1B5}'),
    a("zoomIn", "Zoom in", "OemPlus", "Add", '\u{E8A3}'),
    a("zoomOut", "Zoom out", "OemMinus", "Subtract", '\u{E71F}'),
    a("fit", "Fit to window", "D0", "NumPad0", '\u{E9A6}'),
    a("actualSize", "Actual size (100%)", "", "", '\u{F1B6}'),
    a("fullscreen", "Full screen", "F", "F11", '\u{E740}'),
    a("mini", "Mini player", "Ctrl+M", "", '\u{E944}'),
    a("pin", "Keep on top on/off", "", "", '\u{E718}'),
    a("slideshow", "Slideshow", "F5", "", '\u{E786}'),
    a("info", "File info", "I", "", '\u{E946}'),
    a("open", "Open", "Ctrl+O", "", '\u{E8E5}'),
    a("saveAs", "Save as", "Ctrl+S", "", '\u{E74E}'),
    a("copy", "Copy", "Ctrl+C", "", '\u{E8C8}'),
    a("copyPath", "Copy file path", "", "", '\u{E71B}'),
    a("showInFolder", "Show in folder", "", "", '\u{E838}'),
    a("openWith", "Open with", "", "", '\u{E8A7}'),
    a("delete", "Delete", "Delete", "", '\u{E74D}'),
    a("settings", "Settings", "Ctrl+OemComma", "", '\u{E713}'),
    a("close", "Close window", "", "", '\u{E8BB}'),
    // 2.0's own
    a("jumpBack", "Undo the last jump", "Back", "", '\u{E72C}'),
    a("newWindow", "New window", "Ctrl+N", "", '\u{F1B7}'),
];

/// WPF `Key` names <-> virtual key codes (the names 1.x writes; the first name of a code is the one written).
const NAMES: &[(&str, u16)] = &[
    ("Back", 0x08),
    ("Tab", 0x09),
    ("Return", 0x0D),
    ("Enter", 0x0D),
    ("Pause", 0x13),
    ("Space", 0x20),
    ("PageUp", 0x21),
    ("Prior", 0x21),
    ("PageDown", 0x22),
    ("Next", 0x22),
    ("End", 0x23),
    ("Home", 0x24),
    ("Left", 0x25),
    ("Up", 0x26),
    ("Right", 0x27),
    ("Down", 0x28),
    ("PrintScreen", 0x2C),
    ("Snapshot", 0x2C),
    ("Insert", 0x2D),
    ("Delete", 0x2E),
    ("Apps", 0x5D),
    ("Multiply", 0x6A),
    ("Add", 0x6B),
    ("Subtract", 0x6D),
    ("Decimal", 0x6E),
    ("Divide", 0x6F),
    ("BrowserBack", 0xA6),
    ("BrowserForward", 0xA7),
    ("VolumeMute", 0xAD),
    ("VolumeDown", 0xAE),
    ("VolumeUp", 0xAF),
    ("MediaNextTrack", 0xB0),
    ("MediaPreviousTrack", 0xB1),
    ("MediaStop", 0xB2),
    ("MediaPlayPause", 0xB3),
    ("OemSemicolon", 0xBA),
    ("Oem1", 0xBA),
    ("OemPlus", 0xBB),
    ("OemComma", 0xBC),
    ("OemMinus", 0xBD),
    ("OemPeriod", 0xBE),
    ("OemQuestion", 0xBF),
    ("Oem2", 0xBF),
    ("OemTilde", 0xC0),
    ("Oem3", 0xC0),
    ("OemOpenBrackets", 0xDB),
    ("Oem4", 0xDB),
    ("OemPipe", 0xDC),
    ("Oem5", 0xDC),
    ("OemCloseBrackets", 0xDD),
    ("Oem6", 0xDD),
    ("OemQuotes", 0xDE),
    ("Oem7", 0xDE),
    ("Oem8", 0xDF),
    ("OemBackslash", 0xE2),
    ("Oem102", 0xE2),
];

fn vk_of(name: &str) -> Option<u16> {
    if let Some((_, v)) = NAMES.iter().find(|(n, _)| *n == name) {
        return Some(*v);
    }
    let b = name.as_bytes();
    match b {
        [c] if c.is_ascii_uppercase() => Some(*c as u16),
        [b'D', d] if d.is_ascii_digit() => Some(*d as u16),
        _ if name.starts_with("NumPad") => name[6..].parse::<u16>().ok().filter(|n| *n <= 9).map(|n| 0x60 + n),
        _ if name.starts_with('F') => name[1..].parse::<u16>().ok().filter(|n| (1..=24).contains(n)).map(|n| 0x6F + n),
        _ => None,
    }
}

fn name_of(vk: u16) -> String {
    if let Some((n, _)) = NAMES.iter().find(|(_, v)| *v == vk) {
        return (*n).into();
    }
    match vk {
        0x41..=0x5A => (vk as u8 as char).to_string(),
        0x30..=0x39 => format!("D{}", vk - 0x30),
        0x60..=0x69 => format!("NumPad{}", vk - 0x60),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => format!("Vk{vk}"),
    }
}

/// "Ctrl+Shift+C" (1.x's line format) -> the key. None = not a key this version knows (kept in the line as it is).
pub fn parse(s: &str) -> Option<Combo> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }
    let mut mods = 0u8;
    let mut parts: Vec<&str> = s.split('+').collect();
    // "Ctrl+OemPlus" splits fine; a key that is itself "+" is never written (it is OemPlus / Add)
    let key = parts.pop()?;
    for p in parts {
        match p.trim() {
            "Ctrl" => mods |= CTRL,
            "Shift" => mods |= SHIFT,
            "Alt" => mods |= ALT,
            _ => {}
        }
    }
    let key = key.trim();
    let vk = vk_of(key).or_else(|| key.strip_prefix("Vk").and_then(|n| n.parse::<u16>().ok()))?;
    Some(Combo { vk, mods })
}

/// The key as 1.x writes it in a settings line.
pub fn line_text(c: Combo) -> String {
    let mut s = String::new();
    if c.mods & CTRL != 0 {
        s.push_str("Ctrl+");
    }
    if c.mods & SHIFT != 0 {
        s.push_str("Shift+");
    }
    if c.mods & ALT != 0 {
        s.push_str("Alt+");
    }
    s.push_str(&name_of(c.vk));
    s
}

/// The key as people read it: punctuation keys as the character on this keyboard layout (1.x: ` instead of Oem3).
pub fn display(c: Combo) -> String {
    let mut s = String::new();
    if c.mods & CTRL != 0 {
        s.push_str("Ctrl+");
    }
    if c.mods & SHIFT != 0 {
        s.push_str("Shift+");
    }
    if c.mods & ALT != 0 {
        s.push_str("Alt+");
    }
    let vk = c.vk;
    let oem = (0xBA..=0xC0).contains(&vk) || (0xDB..=0xDF).contains(&vk) || vk == 0xE2;
    let key = if oem && vk != 0xBB {
        let ch = unsafe { MapVirtualKeyW(vk as u32, MAPVK_VK_TO_CHAR) } & 0xFFFF;
        match char::from_u32(ch) {
            Some(x) if ch >= 32 => x.to_uppercase().to_string(),
            _ => match vk {
                0xBC => ",".into(),
                0xBE => ".".into(),
                0xDB => "[".into(),
                0xDD => "]".into(),
                0xDC | 0xE2 => "\\".into(),
                0xBD => "-".into(),
                _ => name_of(vk),
            },
        }
    } else {
        match vk {
            0xBB => "+".into(),
            0x6B => "Num +".into(),
            0x6D => "Num -".into(),
            0x6A => "Num *".into(),
            0x6F => "Num /".into(),
            0x6E => "Num .".into(),
            0x21 => "Page Up".into(),
            0x22 => "Page Down".into(),
            0x0D => "Enter".into(),
            0x08 => "Backspace".into(),
            0x20 => fvlang::t("key.space").into(),
            0x2E => fvlang::t("key.delete").into(),
            0x30..=0x39 => ((vk as u8) as char).to_string(),
            0x60..=0x69 => format!("Num {}", vk - 0x60),
            _ => name_of(vk),
        }
    };
    s.push_str(&key);
    s
}

/// Which keys each action has now.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyMap {
    /// Per action (ACTIONS order): up to two keys.
    pub keys: Vec<Vec<Combo>>,
}

fn defaults(d: &ActionDef) -> Vec<Combo> {
    [d.d1, d.d2].iter().filter_map(|s| parse(s)).collect()
}

pub fn index(id: &str) -> Option<usize> {
    ACTIONS.iter().position(|a| a.id == id)
}

impl KeyMap {
    pub fn from_settings(s: &Settings) -> KeyMap {
        let line = |d: &ActionDef| -> Option<Vec<Combo>> { s.line(&format!("key.{}", d.id)).map(|v| v.split('|').map(|x| x.trim()).filter(|x| !x.is_empty()).take(2).filter_map(parse).collect()) };
        // (a key the user gave to an action is that action's: a new action of 2.0 with the same key took it: second code
        // review, K6)
        let own: Vec<Combo> = ACTIONS.iter().filter_map(line).flatten().collect();
        let keys = ACTIONS
            .iter()
            .map(|d| match s.line(&format!("key.{}", d.id)) {
                // split on "|", drop empties, the first two; a key this version can't read maps nothing
                Some(v) => v.split('|').map(|x| x.trim()).filter(|x| !x.is_empty()).take(2).filter_map(parse).collect(),
                None => defaults(d).into_iter().filter(|c| !own.contains(c)).collect(),
            })
            .collect();
        KeyMap { keys }
    }

    /// Writes the lines: only actions that differ from their defaults; unknown `key.` lines stay as they are.
    pub fn save(&self, s: &mut Settings) {
        for (d, k) in ACTIONS.iter().zip(&self.keys) {
            let key = format!("key.{}", d.id);
            if *k == defaults(d) {
                s.remove_line(&key);
            } else {
                s.set_line(&key, &k.iter().map(|c| line_text(*c)).collect::<Vec<_>>().join("|"));
            }
        }
    }

    /// The action a key belongs to (two actions on one key: the first in the list wins, like 1.x).
    pub fn lookup(&self, c: Combo) -> Option<&'static str> {
        self.keys.iter().position(|k| k.contains(&c)).map(|i| ACTIONS[i].id)
    }

    pub fn has(&self, id: &str, c: Combo) -> bool {
        index(id).map(|i| self.keys[i].contains(&c)).unwrap_or(false)
    }

    /// The first key of an action as text ("" = none): menus and tooltips.
    pub fn text(&self, id: &str) -> String {
        index(id).and_then(|i| self.keys[i].first().copied()).map(display).unwrap_or_default()
    }

    /// Gives `c` to an action's box (`slot` 0 / 1; a new key goes into the first free box), or removes that box's key
    /// (None: the later key moves up). A key can do one thing: it is taken from every other action, and the first
    /// such action is returned (for the message).
    pub fn set(&mut self, action: usize, slot: usize, c: Option<Combo>) -> Option<usize> {
        let Some(c) = c else {
            if slot < self.keys[action].len() {
                self.keys[action].remove(slot);
            }
            return None;
        };
        let mut lost = None;
        for (i, k) in self.keys.iter_mut().enumerate() {
            if i != action && k.contains(&c) {
                k.retain(|x| *x != c);
                lost.get_or_insert(i);
            }
        }
        let k = &mut self.keys[action];
        k.retain(|x| *x != c); // the same key in both boxes keeps one
        let slot = slot.min(k.len());
        if slot < k.len() {
            k[slot] = c;
        } else if k.len() < 2 {
            k.push(c);
        }
        lost
    }

    pub fn reset(&mut self) {
        self.keys = ACTIONS.iter().map(defaults).collect();
    }
}

/// `--test keymap`: the table itself (parsing, 1.x's line format, defaults, conflicts).
pub fn self_test() -> Vec<String> {
    let mut out = Vec::new();
    let mut ok = |name: &str, good: bool, detail: String| out.push(format!("{name}: {} {detail}", if good { "ok" } else { "FAILED" }));
    let s = Settings::parse("");
    let m = KeyMap::from_settings(&s);
    let n_def = ACTIONS.iter().filter(|a| !a.d1.is_empty()).count();
    ok("defaults", m.keys.iter().filter(|k| !k.is_empty()).count() == n_def, format!("({} actions, {} with a key)", ACTIONS.len(), n_def));
    ok("every default parses", ACTIONS.iter().all(|a| (a.d1.is_empty() || parse(a.d1).is_some()) && (a.d2.is_empty() || parse(a.d2).is_some())), String::new());
    // no two defaults share a key
    let mut seen: Vec<(Combo, &str)> = Vec::new();
    let mut clash = Vec::new();
    for (a, k) in ACTIONS.iter().zip(&m.keys) {
        for c in k {
            if let Some((_, o)) = seen.iter().find(|(x, _)| x == c) {
                clash.push(format!("{} / {}", o, a.id));
            }
            seen.push((*c, a.id));
        }
    }
    ok("no default key twice", clash.is_empty(), clash.join(", "));
    ok("round trip", ACTIONS.iter().flat_map(|a| [a.d1, a.d2]).filter(|d| !d.is_empty()).all(|d| parse(d).map(line_text).as_deref() == Some(d)), String::new());
    ok("PageDown = Next", parse("Next") == parse("PageDown") && line_text(parse("Next").unwrap()) == "PageDown", String::new());
    ok("lookup", m.lookup(parse("Ctrl+Shift+C").unwrap()) == Some("copyFrame") && m.lookup(parse("Right").unwrap()) == Some("next") && m.lookup(parse("PageDown").unwrap()) == Some("next") && m.lookup(parse("Shift+Left").unwrap()) == Some("back5"), String::new());
    // 1.x's own test line: an unreadable key maps nothing, the rest stands
    let s2 = Settings::parse("key.rotate=Ctrl+Banana|Ctrl+R\r\nkey.next=\r\nkey.grid=Alt+G|Ctrl+Shift+OemTilde\r\nkey.someNewAction=F9\r\n");
    let m2 = KeyMap::from_settings(&s2);
    ok("1.x line with an unknown key", m2.keys[index("rotate").unwrap()] == vec![parse("Ctrl+R").unwrap()], String::new());
    ok("empty line = no keys", m2.keys[index("next").unwrap()].is_empty() && m2.lookup(parse("Right").unwrap()).is_none(), String::new());
    ok("Alt and Oem keys", m2.keys[index("grid").unwrap()] == vec![Combo { vk: b'G' as u16, mods: ALT }, Combo { vk: 0xC0, mods: CTRL | SHIFT }], String::new());
    let mut s3 = s2.clone();
    m2.save(&mut s3);
    ok("saved lines", s3.line("key.rotate").is_none() && s3.line("key.next") == Some("") && s3.line("key.grid") == Some("Alt+G|Ctrl+Shift+OemTilde") && s3.line("key.someNewAction") == Some("F9") && s3.line("key.previous").is_none(), format!("(rotate {:?}, next {:?}, grid {:?})", s3.line("key.rotate"), s3.line("key.next"), s3.line("key.grid")));
    // giving a key to another action takes it from the old one
    let mut m3 = KeyMap::from_settings(&s);
    let lost = m3.set(index("info").unwrap(), 1, parse("G"));
    ok("conflict", lost == index("grid") && m3.keys[index("grid").unwrap()].is_empty() && m3.keys[index("info").unwrap()].len() == 2 && m3.lookup(parse("G").unwrap()) == Some("info"), String::new());
    m3.set(index("info").unwrap(), 0, None);
    ok("remove moves the later key up", m3.keys[index("info").unwrap()] == vec![parse("G").unwrap()], String::new());
    m3.reset();
    ok("reset", m3 == m, String::new());
    ok("display", display(parse("Ctrl+OemComma").unwrap()) == "Ctrl+," && display(parse("D0").unwrap()) == "0" && display(parse("NumPad0").unwrap()) == "Num 0" && display(parse("PageDown").unwrap()) == "Page Down" && display(parse("OemPlus").unwrap()) == "+" && display(parse("Add").unwrap()) == "Num +", format!("({} | {} | {})", display(parse("Ctrl+OemComma").unwrap()), display(parse("OemOpenBrackets").unwrap()), display(parse("OemPipe").unwrap())));
    out
}
