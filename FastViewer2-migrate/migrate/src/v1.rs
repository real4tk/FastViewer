// FastViewer 1.x (1.32.1) settings.ini, emulated line by line from its source:
//   FastViewer.cs LoadSettings / LoadLine / SaveSettings, Settings.cs LoadOption / OptionLines, CustomLook.cs
//   LoadCustomOption / CustomLines / IsCustomKey, Menus.cs LoadMenuLine / MenuLine, Shortcuts.cs ShortcutLines /
//   MouseLines / Parse, Tracks.cs LoadVolumes / VolumesLine.
// `load` = what 1.x holds after reading a file; `save` = the file 1.x writes from that (its SaveSettings, with the
// Keyboard list built, as in every normal run). So `save(load(t)) == t` means 1.x, reading `t` and saving at once,
// changes nothing: the test that a file 2.0 wrote is a file 1.x is happy with.
use crate::netfmt::{clamp, fmt_double, parse_double, parse_int, parse_long};
use std::collections::BTreeMap;

pub const LOOKS: [&str; 4] = ["Photos", "Clean", "Glass", "Midnight"];
pub const ANIMATIONS: [&str; 4] = ["Auto", "Full", "Reduced", "Off"];
pub const LANGUAGES: [&str; 16] = ["auto", "en", "nl", "de", "ru", "sk", "zh", "fr", "es", "pl", "uk", "it", "pt", "tr", "ja", "ko"];
pub const MOUSE_BUTTONS: [&str; 5] = ["back", "forward", "middle", "double", "click"];
pub const MOUSE_DEFAULTS: [&str; 5] = ["previous", "next", "none", "fullscreen", "play"];
/// Settings > Mouse choices for back / forward / middle / double ("click" offers only play and none).
pub const MOUSE_CHOICES: [&str; 19] = [
    "none", "previous", "next", "play", "skipBack", "skipForward", "mute", "fullscreen", "mini", "grid", "rotate", "fit", "info", "shuffle", "slideshow", "pin", "showInFolder", "openWith", "close",
];
pub const TOP_MENU: [&str; 16] = ["saveAs", "copy", "copyPath", "showInFolder", "delete", "convert", "rotate", "rotateLeft", "saveRotation", "crop", "mini", "pin", "slideshow", "shuffle", "grid", "info"];
pub const VIDEO_MENU: [&str; 14] = ["speeds", "repeat", "copyFrame", "saveFrame", "frameBack", "frameForward", "loopA", "loopB", "changeCover", "subtitles", "trim", "crop", "compatible", "smooth"];
/// Settings > Buttons ids (hide=).
pub const BUTTONS: [&str; 21] = [
    "OpenBtn", "DeleteBtn", "CopyBtn", "RotateBtn", "MiniBtn", "OpenWithBtn", "SlideshowBtn", "GridBtn", "FileFacts", "InfoBtn", "FitBtn", "ZoomBtn", "ZoomGroup", "FullBtn", "PlayBtn", "BackBtn", "FwdBtn", "VolBtn", "LoopBtn", "SubBtn", "Arrows",
];
/// The Custom look's colour parts (CustomLook.cs ColorNames), each as Dark.<part> / Light.<part>.
pub const COLOR_PARTS: [&str; 58] = [
    "WindowBg", "StageBg", "CoverBg", "FullBg", "TopBarBg", "BottomBarBg", "StripBg", "PanelBg", "PanelEdge", "PageBg", "CardBg", "CardEdge", "NavSelected", "TextMain", "TextSecondary", "TextDim", "Divider", "HoverFill", "ControlFill",
    "ControlEdge", "ControlText", "ControlHoverText", "FloatBg", "FloatEdge", "MenuBg", "MenuHover", "MenuEdge", "TipBg", "TipEdge", "ArrowBg", "ArrowEdge", "CenterBg", "CenterHover", "CenterEdge", "SwitchTrack", "SwitchEdge", "SwitchKnob",
    "SwitchKnobOn", "SliderRestFill", "SliderThumbBg", "SliderThumbEdge", "ScrollThumb", "CaptionHover", "CloseHover", "Accent", "AccentText", "ScrimFill", "DialogShade", "DialogBg", "DialogEdge", "DialogFooter", "ThumbPlaceholder",
    "ThumbHover", "BadgeBg", "LoopRangeFill", "LoopRangeEdge", "LensBg", "LensEdge",
];
pub const SHAPE_KEYS: [&str; 8] = ["font", "titleWeight", "roundness", "bars", "seeThrough", "icons", "motionStyle", "motionSpeed"];

/// Settings > Keyboard: (id, default keys), in 1.x's list order.
pub const SHORTCUTS: [(&str, &[&str]); 58] = [
    ("next", &["Right", "PageDown"]), ("previous", &["Left", "PageUp"]), ("first", &["Home"]), ("last", &["End"]), ("shuffle", &["X"]), ("grid", &["G"]), ("strip", &[]),
    ("play", &["Space", "K"]), ("skipBack", &["J"]), ("skipForward", &["L"]), ("back5", &["Shift+Left"]), ("forward5", &["Shift+Right"]), ("frameBack", &["OemComma"]),
    ("frameForward", &["OemPeriod"]), ("loopA", &["OemOpenBrackets"]), ("loopB", &["OemCloseBrackets"]), ("loopStop", &["OemPipe", "OemBackslash"]), ("repeat", &["R"]),
    ("stats", &["Ctrl+Shift+P"]), ("volumeUp", &["Up"]), ("volumeDown", &["Down"]), ("mute", &["M"]), ("speedDown", &[]), ("speedUp", &[]), ("speedNormal", &[]),
    ("trim", &["Ctrl+T"]), ("crop", &["C"]), ("saveFrame", &[]), ("copyFrame", &["Ctrl+Shift+C"]), ("compatible", &[]), ("subtitles", &["S"]), ("autoCaptions", &[]),
    ("burnCaptions", &[]), ("editSubs", &["Ctrl+E"]), ("words", &["W"]), ("toJpg", &[]), ("toPng", &[]), ("rotate", &["Ctrl+R"]), ("rotateLeft", &["Ctrl+Shift+R"]), ("saveRotation", &[]),
    ("zoomIn", &["OemPlus", "Add"]), ("zoomOut", &["OemMinus", "Subtract"]), ("fit", &["D0", "NumPad0"]), ("actualSize", &[]), ("fullscreen", &["F", "F11"]), ("mini", &["Ctrl+M"]),
    ("pin", &[]), ("slideshow", &["F5"]), ("info", &["I"]), ("open", &["Ctrl+O"]), ("saveAs", &["Ctrl+S"]), ("copy", &["Ctrl+C"]), ("copyPath", &[]), ("showInFolder", &[]),
    ("openWith", &[]), ("delete", &["Delete"]), ("settings", &["Ctrl+OemComma"]), ("close", &[]),
];

/// OptionLines in 1.x's order with the value 1.x writes when it never read the line (its field's start value).
/// Not here: volume, muted, loop, maximized, bounds (first, from the window), topMenu / videoMenu (only when not the
/// usual menus), the Custom look, key.* and mouse.* (after the options).
pub const OPTIONS: [(&str, &str); 59] = [
    ("autoplay", "1"), ("dim", "1"), ("confirmDelete", "1"), ("wheelZooms", "0"), ("actualSize", "0"), ("wrap", "1"), ("hideDelay", "2.5"), ("slideSeconds", "4"), ("show", "0"), ("order", "0"),
    ("skipBack", "10"), ("skipForward", "30"), ("pinned", "0"), ("preload", "2"), ("resume", "1"), ("saveRotation", "0"), ("rotateLeft", "0"), ("autoUpdate", "1"), ("playNext", "0"),
    ("keepReady", "1"), ("backgroundTold", "0"), ("miniVolume", "0"), ("tips", "1"), ("animations", "Auto"), ("fileTransition", "None"), ("strip", "0"), ("centerPlay", "0"),
    ("fadePaused", "0"), ("look", "Photos"), ("lookMode", "Auto"), ("hide", ""), ("gridNames", "0"), ("gridSize", "1"), ("gridSort", "0"), ("discordMb", "20"), ("discordBurn", "0"),
    ("soundMix", "1"), ("soundVol", ""), ("soundChoice", "0"), ("keepSpeed", "0"), ("evenVolume", "1"), ("ownPlayer", "1"), ("speedPitch", "0"), ("subs", "1"), ("subsOrig", "1"),
    ("subsEn", "1"), ("learnWords", "1"), ("learnPause", "1"), ("learnTo", "0"), ("learnEnTo", "0"), ("lineEngine", "0"), ("yandexKey", ""), ("subSize", "1"), ("captionLang", "auto"), ("captionEngine", "0"), ("lastUpdateCheck", "0"), ("miniLong", "480"), ("miniLeft", "NaN"), ("miniTop", "NaN"),
];
pub const WINDOW_KEYS: [&str; 5] = ["volume", "muted", "loop", "maximized", "bounds"];
/// Old lines 1.x still understands but never writes.
pub const LEGACY_KEYS: [&str; 4] = ["filter", "music", "speeds", "arrows"];

pub fn is_custom_key(k: &str) -> bool {
    if let Some(p) = k.strip_prefix("Dark.").or_else(|| k.strip_prefix("Light.")) {
        return COLOR_PARTS.contains(&p.trim_end_matches('+'));
    }
    SHAPE_KEYS.contains(&k)
}

/// Every key 1.x reads (any value): the window lines, the options, legacy lines, menus, the Custom look, key.*,
/// mouse.<known button>. Anything else 1.x skips (and drops when it saves).
/// (With FastViewer 1.34.0's lines, "Learn words from subtitles": the user's own build, never published. 2.0 shares them
/// in place since 2.0.0-beta.5, by the user's decision of 21 Dec 2026, with %APPDATA%\FastViewer\words.jsonl and the add-on
/// folder %LOCALAPPDATA%\FastViewer\Dictionary. 1.33 and older don't know them and drop them when they save.)
pub fn is_v1_key(k: &str) -> bool {
    WINDOW_KEYS.contains(&k)
        || OPTIONS.iter().any(|(o, _)| *o == k)
        || LEGACY_KEYS.contains(&k)
        || k == "topMenu"
        || k == "videoMenu"
        || k == "customBase"
        || k == "customName"
        || k.starts_with("custom.")
        || k.starts_with("key.")
        || k.strip_prefix("mouse.").map(|b| MOUSE_BUTTONS.contains(&b)).unwrap_or(false)
}

/// What 1.x holds after reading settings.ini.
#[derive(Clone, Debug, PartialEq)]
pub struct V1 {
    pub volume: String,
    pub muted: bool,
    pub looped: bool,
    pub maximized: bool,
    /// The window's place as 1.x writes it back, None = the line was missing or unusable (1.x then writes wherever
    /// its window opened, which only the real 1.x knows).
    pub bounds: Option<String>,
    /// Each OPTIONS key -> the value 1.x writes.
    pub opts: BTreeMap<&'static str, String>,
    /// Hidden buttons (a set; insertion order, as .NET's HashSet without removals).
    pub hidden: Vec<String>,
    pub top: (Vec<String>, Vec<String>),
    pub video: (Vec<String>, Vec<String>),
    pub custom_base: String,
    pub custom_name: String,
    pub custom: BTreeMap<String, String>,
    /// savedKeys: id -> keys line, in the order first seen.
    pub keys: Vec<(String, String)>,
    pub mouse: Vec<(&'static str, String)>,
    /// Lines 1.x can't read (its parse throws: the line is skipped, the value before it stays).
    pub skipped: Vec<String>,
}

impl Default for V1 {
    fn default() -> V1 {
        V1 {
            volume: "0.8".into(),
            muted: false,
            looped: false,
            maximized: false,
            bounds: None,
            opts: OPTIONS.iter().map(|(k, v)| (*k, v.to_string())).collect(),
            hidden: Vec::new(),
            top: (TOP_MENU.iter().map(|s| s.to_string()).collect(), Vec::new()),
            video: (VIDEO_MENU.iter().map(|s| s.to_string()).collect(), Vec::new()),
            custom_base: "Photos".into(),
            custom_name: "My look".into(),
            custom: BTreeMap::new(),
            keys: Vec::new(),
            mouse: MOUSE_BUTTONS.iter().zip(MOUSE_DEFAULTS).map(|(b, d)| (*b, d.to_string())).collect(),
            skipped: Vec::new(),
        }
    }
}

fn b(x: bool) -> String {
    if x { "1" } else { "0" }.into()
}
fn num(v: &str) -> Result<f64, ()> {
    parse_double(v).ok_or(())
}
fn int(v: &str) -> Result<i32, ()> {
    parse_int(v).ok_or(())
}
/// C#'s (int) cast of a clamped double (truncates toward zero).
fn trunc(x: f64) -> i32 {
    x.trunc() as i32
}
/// First `n` UTF-16 units, as .NET's Substring(0, n).
fn utf16_prefix(s: &str, n: usize) -> String {
    let u: Vec<u16> = s.encode_utf16().take(n).collect();
    String::from_utf16_lossy(&u)
}

impl V1 {
    pub fn load(text: &str) -> V1 {
        let doc = crate::ini::Doc::parse(text.as_bytes());
        V1::load_doc(&doc)
    }

    pub fn load_doc(doc: &crate::ini::Doc) -> V1 {
        let mut s = V1::default();
        for line in doc.lines() {
            let Some((k, v)) = crate::ini::kv(line) else { continue };
            if s.load_line(k, v).is_err() {
                s.skipped.push(line.to_string());
            }
        }
        s
    }

    fn opt(&mut self, k: &'static str, v: String) {
        self.opts.insert(k, v);
    }

    /// One line, as LoadLine / LoadOption / LoadCustomOption do it. Err = 1.x's parse threw (line skipped).
    pub fn load_line(&mut self, k: &str, v: &str) -> Result<(), ()> {
        let key = OPTIONS.iter().map(|(o, _)| *o).find(|o| *o == k);
        match k {
            "volume" => self.volume = fmt_double(clamp(num(v)?, 0.0, 2.0, 0.8)),
            "muted" => self.muted = v == "1",
            "loop" => self.looped = v == "1",
            "maximized" => {
                if v == "1" {
                    self.maximized = true
                }
            }
            "bounds" => {
                if v.trim() == "Empty" {
                    return Ok(());
                }
                let p: Vec<&str> = v.split(',').collect();
                if p.len() != 4 {
                    return Err(());
                }
                let n: Vec<f64> = p.iter().map(|x| num(x)).collect::<Result<_, _>>()?;
                if n[2] < 0.0 || n[3] < 0.0 {
                    return Err(()); // Rect: negative size throws
                }
                // 1.x then keeps it only if it is at least its minimum size and on a screen (not known here)
                self.bounds = Some(n.iter().map(|x| fmt_double(*x)).collect::<Vec<_>>().join(","));
            }
            "autoplay" | "dim" | "confirmDelete" | "wheelZooms" | "actualSize" | "wrap" | "pinned" | "resume" | "saveRotation" | "rotateLeft" | "autoUpdate" | "playNext" | "keepReady"
            | "backgroundTold" | "miniVolume" | "strip" | "fadePaused" | "gridNames" | "subs" | "discordBurn" | "keepSpeed" => self.opt(key.unwrap(), b(v == "1")),
            "tips" | "subsOrig" | "subsEn" | "soundMix" | "evenVolume" | "ownPlayer" | "learnWords" | "learnPause" => self.opt(key.unwrap(), b(v != "0")),
            "learnTo" | "learnEnTo" => self.opt(key.unwrap(), trunc(clamp(num(v)?, 0.0, 1.0, 0.0)).to_string()),
            "lineEngine" => self.opt("lineEngine", trunc(clamp(num(v)?, 0.0, 2.0, 0.0)).to_string()),
            "yandexKey" => self.opt("yandexKey", v.into()),
            "speedPitch" => self.opt("speedPitch", b(v == "1")),
            "hideDelay" => self.opt("hideDelay", fmt_double(clamp(num(v)?, 0.0, 60.0, 2.5))),
            "slideSeconds" => self.opt("slideSeconds", trunc(clamp(num(v)?, 1.0, 60.0, 4.0)).to_string()),
            "show" => self.opt("show", trunc(clamp(num(v)?, 0.0, 4.0, 0.0)).to_string()),
            "filter" => self.opt("show", [0, 3, 2][trunc(clamp(num(v)?, 0.0, 2.0, 0.0)) as usize].to_string()),
            "music" => {
                if v == "0" && self.opts["show"] == "0" {
                    self.opt("show", "1".into())
                }
            }
            "speeds" => {}
            "order" => self.opt("order", trunc(clamp(num(v)?, 0.0, 3.0, 0.0)).to_string()),
            "skipBack" => self.opt("skipBack", trunc(clamp(num(v)?, 1.0, 600.0, 10.0)).to_string()),
            "skipForward" => self.opt("skipForward", trunc(clamp(num(v)?, 1.0, 600.0, 30.0)).to_string()),
            "preload" => self.opt("preload", int(v)?.clamp(1, 3).to_string()),
            "animations" => self.opt("animations", if ANIMATIONS.contains(&v) { v.into() } else { "Auto".into() }),
            "fileTransition" => self.opt("fileTransition", if v == "Crossfade" { "Crossfade" } else { "None" }.into()),
            "centerPlay" => self.opt("centerPlay", int(v)?.clamp(0, 2).to_string()),
            "arrows" => {
                if v == "0" && !self.hidden.iter().any(|h| h == "Arrows") {
                    self.hidden.push("Arrows".into())
                }
            }
            "look" => self.opt("look", v.into()),
            "lookMode" => self.opt("lookMode", if v == "Dark" || v == "Light" { v.into() } else { "Auto".into() }),
            "hide" => {
                self.hidden.clear();
                for id in v.split(',').filter(|x| !x.is_empty()) {
                    let id = id.trim().to_string();
                    if !self.hidden.contains(&id) {
                        self.hidden.push(id);
                    }
                }
            }
            "topMenu" => self.top = load_menu(&TOP_MENU, v),
            "videoMenu" => self.video = load_menu(&VIDEO_MENU, v),
            "gridSize" => self.opt("gridSize", int(v)?.clamp(0, 2).to_string()),
            "gridSort" => self.opt("gridSort", int(v)?.clamp(0, 7).to_string()),
            "subSize" => self.opt("subSize", int(v)?.clamp(0, 2).to_string()),
            "soundChoice" => self.opt("soundChoice", int(v)?.clamp(0, 16).to_string()),
            "captionLang" => self.opt("captionLang", if LANGUAGES.contains(&v) { v.into() } else { "auto".into() }),
            "captionEngine" => self.opt("captionEngine", trunc(clamp(num(v)?, 0.0, 2.0, 0.0)).to_string()),
            "soundVol" => {
                let list: Vec<String> = v.split(',').filter(|x| !x.is_empty()).filter_map(|x| parse_int(x.trim())).take(16).map(|x| x.clamp(0, 200).to_string()).collect();
                self.opt("soundVol", list.join(","))
            }
            "discordMb" => {
                let mb = int(v)?;
                self.opt("discordMb", if mb == 50 || mb == 500 { mb } else { 20 }.to_string())
            }
            "lastUpdateCheck" => {
                let t = parse_long(v).ok_or(())?;
                if !(0..=3_155_378_975_999_999_999).contains(&t) {
                    return Err(());
                }
                self.opt("lastUpdateCheck", t.to_string())
            }
            "miniLong" => self.opt("miniLong", fmt_double(clamp(num(v)?, 120.0, 4000.0, 480.0))),
            "miniLeft" => self.opt("miniLeft", fmt_double(num(v)?)),
            "miniTop" => self.opt("miniTop", fmt_double(num(v)?)),
            "customBase" => self.custom_base = if !v.is_empty() && v != "Custom" { v.into() } else { "Photos".into() },
            "customName" => self.custom_name = if !v.is_empty() { utf16_prefix(v, 40) } else { "My look".into() },
            _ => {
                if let Some(ck) = k.strip_prefix("custom.") {
                    if is_custom_key(ck) {
                        self.custom.insert(ck.to_string(), v.to_string());
                    }
                } else if let Some(id) = k.strip_prefix("key.") {
                    match self.keys.iter_mut().find(|(a, _)| a == id) {
                        Some(e) => e.1 = v.into(),
                        None => self.keys.push((id.to_string(), v.to_string())),
                    }
                } else if let Some(bt) = k.strip_prefix("mouse.") {
                    if let Some(m) = self.mouse.iter_mut().find(|(x, _)| *x == bt) {
                        m.1 = v.into();
                    }
                }
            }
        }
        Ok(())
    }

    /// The file 1.x writes (SaveSettings), as (key, value) lines in order. `bounds` None -> the line is written as
    /// "bounds=<window>" (whatever the real window is).
    pub fn save_lines(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = vec![
            ("volume".into(), self.volume.clone()),
            ("muted".into(), b(self.muted)),
            ("loop".into(), b(self.looped)),
            ("maximized".into(), b(self.maximized)),
            ("bounds".into(), self.bounds.clone().unwrap_or_else(|| "<window>".into())),
        ];
        for (k, _) in OPTIONS.iter() {
            let v = if *k == "hide" { self.hidden.join(",") } else { self.opts[k].clone() };
            out.push((k.to_string(), v));
        }
        if let Some(l) = menu_line(&TOP_MENU, &self.top) {
            out.push(("topMenu".into(), l));
        }
        if let Some(l) = menu_line(&VIDEO_MENU, &self.video) {
            out.push(("videoMenu".into(), l));
        }
        out.push(("customBase".into(), self.custom_base.clone()));
        out.push(("customName".into(), self.custom_name.replace(['\r', '\n'], " ")));
        for (k, v) in &self.custom {
            out.push((format!("custom.{k}"), v.clone()));
        }
        for (id, defaults) in SHORTCUTS.iter() {
            let keys: Vec<&str> = match self.keys.iter().find(|(a, _)| a == id) {
                Some((_, line)) => line.split('|').filter(|x| !x.is_empty()).take(2).collect(),
                None => defaults.to_vec(),
            };
            let codes: Vec<u64> = keys.iter().map(|k| key_code(k)).collect();
            let dcodes: Vec<u64> = defaults.iter().map(|k| key_code(k)).collect();
            if codes != dcodes {
                out.push((format!("key.{id}"), keys.join("|")));
            }
        }
        for (bt, v) in &self.mouse {
            out.push((format!("mouse.{bt}"), v.clone()));
        }
        out
    }

    pub fn save_text(&self) -> String {
        self.save_lines().into_iter().map(|(k, v)| format!("{k}={v}\r\n")).collect()
    }

    /// The value 1.x writes for a key (as save_lines does), None for keys it doesn't write.
    pub fn written(&self, key: &str) -> Option<String> {
        self.save_lines().into_iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }
}

fn load_menu(known: &[&str], v: &str) -> (Vec<String>, Vec<String>) {
    let mut order: Vec<String> = Vec::new();
    let mut hidden: Vec<String> = Vec::new();
    for raw in v.split(',').filter(|x| !x.is_empty()) {
        let token = raw.trim();
        let id = token.trim_start_matches('-');
        if !known.contains(&id) || order.iter().any(|o| o == id) {
            continue;
        }
        order.push(id.into());
        if token.starts_with('-') {
            hidden.push(id.into());
        }
    }
    for k in known {
        if !order.iter().any(|o| o == k) {
            order.push(k.to_string());
        }
    }
    (order, hidden)
}

fn menu_line(known: &[&str], m: &(Vec<String>, Vec<String>)) -> Option<String> {
    if m.1.is_empty() && m.0.iter().map(|s| s.as_str()).eq(known.iter().copied()) {
        return None;
    }
    Some(m.0.iter().map(|id| if m.1.contains(id) { format!("-{id}") } else { id.clone() }).collect::<Vec<_>>().join(","))
}

/// Shortcuts.cs Parse: modifiers Ctrl / Shift / Alt (exact words) before the last '+', then WPF's Key name
/// (Enum.TryParse: case-sensitive, aliases equal). 0 = not a key.
pub fn key_code(text: &str) -> u64 {
    let parts: Vec<&str> = text.split('+').collect();
    let mut mods = 0u64;
    for p in &parts[..parts.len() - 1] {
        match *p {
            "Ctrl" => mods |= 1,
            "Shift" => mods |= 2,
            "Alt" => mods |= 4,
            _ => {}
        }
    }
    match wpf_key(parts[parts.len() - 1]) {
        Some(k) => k | (mods << 16),
        None => 0,
    }
}

/// WPF System.Windows.Input.Key values for names 1.x writes (and their enum aliases).
fn wpf_key(n: &str) -> Option<u64> {
    let named: &[(&str, u64)] = &[
        ("Cancel", 1), ("Back", 2), ("Tab", 3), ("LineFeed", 4), ("Clear", 5), ("Return", 6), ("Enter", 6), ("Pause", 7), ("Capital", 8), ("CapsLock", 8), ("Escape", 13), ("Space", 18),
        ("Prior", 19), ("PageUp", 19), ("Next", 20), ("PageDown", 20), ("End", 21), ("Home", 22), ("Left", 23), ("Up", 24), ("Right", 25), ("Down", 26), ("Select", 27), ("Print", 28),
        ("Execute", 29), ("Snapshot", 30), ("PrintScreen", 30), ("Insert", 31), ("Delete", 32), ("Help", 33), ("LWin", 70), ("RWin", 71), ("Apps", 72), ("Sleep", 73),
        ("Multiply", 84), ("Add", 85), ("Separator", 86), ("Subtract", 87), ("Decimal", 88), ("Divide", 89), ("NumLock", 114), ("Scroll", 115), ("LeftShift", 116), ("RightShift", 117),
        ("LeftCtrl", 118), ("RightCtrl", 119), ("LeftAlt", 120), ("RightAlt", 121), ("BrowserBack", 122), ("BrowserForward", 123), ("BrowserRefresh", 124), ("BrowserStop", 125),
        ("BrowserSearch", 126), ("BrowserFavorites", 127), ("BrowserHome", 128), ("VolumeMute", 129), ("VolumeDown", 130), ("VolumeUp", 131), ("MediaNextTrack", 132),
        ("MediaPreviousTrack", 133), ("MediaStop", 134), ("MediaPlayPause", 135), ("Oem1", 140), ("OemSemicolon", 140), ("OemPlus", 141), ("OemComma", 142), ("OemMinus", 143),
        ("OemPeriod", 144), ("Oem2", 145), ("OemQuestion", 145), ("Oem3", 146), ("OemTilde", 146), ("Oem4", 149), ("OemOpenBrackets", 149), ("Oem5", 150), ("OemPipe", 150),
        ("Oem6", 151), ("OemCloseBrackets", 151), ("Oem7", 152), ("OemQuotes", 152), ("Oem8", 153), ("Oem102", 154), ("OemBackslash", 154),
    ];
    if let Some((_, c)) = named.iter().find(|(x, _)| *x == n) {
        return Some(*c);
    }
    let bs = n.as_bytes();
    if bs.len() == 1 && bs[0].is_ascii_uppercase() {
        return Some(44 + (bs[0] - b'A') as u64);
    }
    if bs.len() == 2 && bs[0] == b'D' && bs[1].is_ascii_digit() {
        return Some(34 + (bs[1] - b'0') as u64);
    }
    if let Some(d) = n.strip_prefix("NumPad") {
        if d.len() == 1 && d.as_bytes()[0].is_ascii_digit() {
            return Some(74 + (d.as_bytes()[0] - b'0') as u64);
        }
    }
    if let Some(f) = n.strip_prefix('F') {
        if let Ok(i) = f.parse::<u64>() {
            if (1..=24).contains(&i) && !f.starts_with('0') {
                return Some(89 + i);
            }
        }
    }
    // Enum.TryParse also takes a plain number
    n.trim().parse::<u64>().ok()
}

/// The value 1.x writes back for `key=value` read on its own (into a fresh 1.x), None when 1.x skips the line or
/// doesn't write such a key at all. Two values are the same to 1.x when this gives the same text.
pub fn norm(key: &str, value: &str) -> Option<String> {
    let mut s = V1::default();
    s.load_line(key, value).ok()?;
    match key {
        "hide" | "arrows" => Some(s.hidden.join(",")),
        "topMenu" => Some(menu_line(&TOP_MENU, &s.top).unwrap_or_default()),
        "videoMenu" => Some(menu_line(&VIDEO_MENU, &s.video).unwrap_or_default()),
        "maximized" => Some(b(s.maximized)),
        "filter" | "music" => s.written("show"),
        _ if key.starts_with("custom.") => s.custom.get(&key[7..]).cloned(),
        _ if key.starts_with("key.") => {
            let id = &key[4..];
            let line: Vec<&str> = value.split('|').filter(|x| !x.is_empty()).take(2).collect();
            match SHORTCUTS.iter().find(|(a, _)| *a == id) {
                // known action: the keys it ends up with (codes), shown as written
                Some(_) => s.written(key).or_else(|| Some("<default>".into())),
                None => Some(line.join("|")),
            }
        }
        _ => s.written(key),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rules_from_the_source() {
        assert_eq!(norm("preload", "9").as_deref(), Some("3"));
        assert_eq!(norm("preload", "2.5"), None); // int.Parse throws
        assert_eq!(norm("slideSeconds", "4.9").as_deref(), Some("4"));
        assert_eq!(norm("hideDelay", "abc"), None);
        assert_eq!(norm("filter", "1").as_deref(), Some("3"));
        assert_eq!(norm("tips", "yes").as_deref(), Some("1"));
        assert_eq!(norm("autoplay", "yes").as_deref(), Some("0"));
        assert_eq!(norm("discordMb", "10").as_deref(), Some("20"));
        assert_eq!(norm("look", "Halo").as_deref(), Some("Halo")); // kept as text (shows Photos)
        assert_eq!(norm("animations", "On").as_deref(), Some("Auto"));
        assert_eq!(norm("topMenu", "copy,saveAs,wallpaper").as_deref(), Some("copy,saveAs,copyPath,showInFolder,delete,convert,rotate,rotateLeft,saveRotation,crop,mini,pin,slideshow,shuffle,grid,info"));
        assert_eq!(norm("topMenu", &TOP_MENU.join(",")).as_deref(), Some(""));
        assert_eq!(norm("custom.barShade", "on"), None);
        assert_eq!(norm("custom.Dark.Accent+", "#000000").as_deref(), Some("#000000"));
        assert_eq!(norm("soundVol", "200, 25,x,300").as_deref(), Some("200,25,200"));
        assert_eq!(norm("key.next", "Right|Next").as_deref(), Some("<default>"));
        assert_eq!(norm("key.settings", "Oem3").as_deref(), Some("Oem3"));
        assert_eq!(norm("mouse.wheel", "x"), None);
    }
    #[test]
    fn a_1x_file_is_its_own_save() {
        let mut v = V1::default();
        v.bounds = Some("360,140,1200,760".into());
        let t = v.save_text();
        assert_eq!(V1::load(&t).save_text(), t);
    }
}
