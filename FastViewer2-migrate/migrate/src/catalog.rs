// Every line FastViewer 1.x keeps in settings.ini, and what 2.0 does with it. `fvmig table` writes this as
// SETTINGS-1x.md; tests check that it names every key 1.x's source reads and writes (tests\source_check.py) and that
// every "same" key really is read by 2.0's app (appcheck).
use crate::v1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fate {
    /// 2.0 reads and writes it with 1.x's meaning, into 1.x's own file.
    Same,
    /// 2.0 reads it; some 2.0 values 1.x can't hold: those stay in 2.0's own file and 1.x keeps (or gets the
    /// nearest) value it knows.
    Mapped,
    /// Not used by 2.0 yet (a later phase connects it); left exactly as it is for 1.x and for that phase.
    Later,
    /// Only 1.x needs it; 2.0 never changes it, so going back to 1.x finds it as it was.
    Only1x,
    /// An old line 1.x converts when it reads it (and never writes); 2.0 does the same.
    Legacy,
}

impl Fate {
    pub fn word(self) -> &'static str {
        match self {
            Fate::Same => "same",
            Fate::Mapped => "mapped",
            Fate::Later => "kept, used later",
            Fate::Only1x => "kept for 1.x",
            Fate::Legacy => "old line, converted",
        }
    }
}

/// Lines that record where the user left things, not choices (6 Dec decision: volume, muted, bounds,
/// miniLong / miniLeft / miniTop always follow 1.x, the everyday app, never the beta; maximized and
/// the one-time background notice are the same kind). When a 2.0 beta's settings are taken in, these follow 1.x.
pub const WHERE_LEFT: [&str; 8] = ["volume", "muted", "maximized", "bounds", "backgroundTold", "miniLong", "miniLeft", "miniTop"];

pub struct Entry {
    pub key: &'static str,
    pub fate: Fate,
    /// What the line is, in plain words (1.x's default in brackets).
    pub what: &'static str,
    /// What 2.0 does with it.
    pub two: &'static str,
}

const fn e(key: &'static str, fate: Fate, what: &'static str, two: &'static str) -> Entry {
    Entry { key, fate, what, two }
}

use Fate::*;

/// In 1.x's write order (volume ... mouse.click), then the old lines.
pub const ENTRIES: &[Entry] = &[
    e("volume", Same, "Volume 0-2 (0.8)", "Same. 2.0 keeps two decimals: a 1.x value like 0.753 counts as unchanged, never rewritten."),
    e("muted", Same, "Muted (0)", "Same."),
    e("loop", Same, "Repeat videos (0)", "Same (Repeat)."),
    e("maximized", Same, "Window maximized (0)", "Same."),
    e("bounds", Same, "Window place and size x,y,w,h in DIPs", "Same (2.0's normal-window place, also in DIPs)."),
    e("autoplay", Same, "Autoplay videos (1)", "Same."),
    e("dim", Same, "Dim the video while the controls show (1)", "Same."),
    e("confirmDelete", Same, "Ask before deleting (1)", "Same."),
    e("wheelZooms", Same, "Mouse wheel zooms instead of switching (0)", "Same."),
    e("actualSize", Same, "Small photos at actual size (0)", "Same."),
    e("wrap", Same, "Go back to the start after the last file (1)", "Same."),
    e("hideDelay", Same, "Hide the controls after n seconds, 0 never (2.5)", "Same."),
    e("slideSeconds", Same, "Slideshow seconds per photo (4)", "Same."),
    e("show", Same, "Show: 0 everything, 1 photos+videos, 2 photos, 3 videos, 4 music (0)", "Same."),
    e("order", Same, "Order: 0 like File Explorer, 1 name, 2 newest, 3 oldest (0)", "Same."),
    e("skipBack", Same, "Skip back seconds (10)", "Same."),
    e("skipForward", Same, "Skip forward seconds (30)", "Same."),
    e("pinned", Same, "Keep on top (0)", "Same."),
    e("preload", Mapped, "Files loaded ahead each way, 1-3 (2)", "Same for 1-3. 2.0 can also turn it off: then 1.x gets preload=1 and 2.0 keeps preloadOff=1 in its own file."),
    e("resume", Same, "Continue where you left off (1)", "Same (places in positions.txt, shared)."),
    e("saveRotation", Same, "Also save a turn into the file (0)", "Same."),
    e("rotateLeft", Same, "The rotate button turns left (0)", "Same (2.0 reads the kept line: viewer_bars.rs)."),
    e("autoUpdate", Same, "Check for updates at start (1)", "Used since 4d: kept as a line, read elsewhere (system.rs, in 1.x's format)."),
    e("playNext", Same, "When a video ends: play the next file (0)", "Same."),
    e("keepReady", Same, "Stay ready in the background (1)", "Same."),
    e("backgroundTold", Same, "The one-time background notice was shown (0)", "Same."),
    e("miniVolume", Same, "Volume button in the mini player (0)", "Same."),
    e("tips", Same, "Tips when pointing at a button (1)", "Same."),
    e("animations", Mapped, "Animations: Auto, Full, Reduced, Off (Auto)", "Same for those four. An old 2.0 \"On\" is written to 1.x as Full."),
    e("fileTransition", Same, "Transition between files: None or Crossfade (None)", "Same (Settings > Viewing > Fade between files, phase 5). Like 1.x: only a Crossfade value turns it on."),
    e("strip", Same, "Thumbnail strip (0)", "Same."),
    e("centerPlay", Same, "Play button in the middle: 0 show, 1 when paused, 2 hide (0)", "Same."),
    e("fadePaused", Same, "Controls fade on a paused video too (0)", "Same."),
    e("look", Mapped, "Look: Photos, Clean, Glass, Midnight, Custom (Photos)", "Same for 1.x's looks. 2.0's own looks (Halo, Ink, Neutral) stay in 2.0's file; 1.x keeps the look you had there."),
    e("lookMode", Same, "Dark / Light / Auto (Auto)", "Same."),
    e("hide", Mapped, "Hidden buttons, comma list (none)", "Read for 1.x's looks (2.0's bar editor adds bar.<look>.* lines in its own file). 1.x keeps button ids it doesn't know in this line (it ignores them), so 2.0's own ids go into it too."),
    e("gridNames", Same, "File names under grid tiles (0)", "Same."),
    e("gridSize", Same, "Grid tiles 0 small, 1 medium, 2 large (1)", "Same."),
    e("gridSort", Same, "Grid sort 0-7 (0)", "Same."),
    e("discordMb", Mapped, "Send to Discord size 20 / 50 / 500 MB (20)", "Same for 20/50/500. 2.0's 10 MB stays in 2.0's file; 1.x gets 20."),
    e("discordBurn", Same, "Burn captions into a Discord copy (0)", "Used since 4c (burned captions), the same meaning."),
    e("soundMix", Same, "Saving mixes the sound tracks into one (1)", "Same (0 = keep the tracks separate)."),
    e("soundVol", Same, "Sound volume per source in %, e.g. 200,25 (all 100)", "Same (your 200% game volume stays)."),
    e("soundChoice", Same, "Track button: 0 everything, n only source n (0)", "Same."),
    e("keepSpeed", Same, "Saving at another speed keeps it (0)", "Same."),
    e("evenVolume", Same, "Even out volume (1)", "Same (loudness.txt shared)."),
    e("ownPlayer", Only1x, "1.x: FastViewer's own video player (1)", "2.0 always plays with its own player, so it never reads or changes this line."),
    e("speedPitch", Same, "1 = the pitch changes with the speed (0)", "Same."),
    e("subs", Same, "Show subtitles (1)", "Used since 4c: kept as a line, read elsewhere (the captions)."),
    e("subsOrig", Same, "Subtitles: show the original language (1)", "Used since 4c: kept as a line, read elsewhere (the captions), the same meaning."),
    e("subsEn", Same, "Subtitles: show the English translation (1)", "Used since 4c: kept as a line, read elsewhere (the captions), the same meaning."),
    e("learnWords", Same, "1.34: click words in subtitles (1)", "Used since 2.0.0-beta.5: kept as a line, read elsewhere (the word card), the same meaning."),
    e("learnPause", Same, "1.34: pause while pointing at subtitles (1)", "Used since 2.0.0-beta.5: kept as a line, read elsewhere (the word card), the same meaning."),
    e("learnTo", Same, "1.34: Russian words in 0 English, 1 Dutch (0)", "Used since 2.0.0-beta.5: kept as a line, read elsewhere (the word card), the same meaning."),
    e("learnEnTo", Same, "1.34: English words in 0 Russian, 1 Dutch (0)", "Used since 2.0.0-beta.5: kept as a line, read elsewhere (the word card), the same meaning."),
    e("lineEngine", Same, "1.34: translating the whole line: 0 on this PC, 1 Yandex, 2 off (0)", "Used since 2.0.0-beta.5: kept as a line, read elsewhere (the word card), the same meaning."),
    e("yandexKey", Same, "1.34: the user's Yandex key, encrypted by Windows for this user (empty)", "Used since 2.0.0-beta.5: kept as a line, read elsewhere, with the same Windows encryption; never shown whole."),
    e("subSize", Same, "Subtitle size 0-2 (1)", "Used since 4c: kept as a line, read elsewhere (the captions), the same meaning."),
    e("captionLang", Same, "Language spoken in your videos (auto)", "Used since 4c: kept as a line, read elsewhere (the captions), the same meaning."),
    e("captionEngine", Same, "Caption engine 0 automatic, 1 Parakeet, 2 Whisper (0)", "Used since 4c: kept as a line, read elsewhere (the captions), the same meaning."),
    e("lastUpdateCheck", Later, "When updates were last checked (.NET ticks)", "Phase 4d (FastViewer2-system converts the ticks both ways). Left as it is."),
    e("miniLong", Same, "Mini player's long side (480)", "Same."),
    e("miniLeft", Same, "Mini player's place, left (NaN = not yet)", "Same."),
    e("miniTop", Same, "Mini player's place, top (NaN = not yet)", "Same."),
    e("topMenu", Mapped, "Top \"...\" menu order, -id = hidden (only when changed)", "Same for 1.x's items. Items 2.0 added stay in 2.0's file (1.x gets the line without them)."),
    e("videoMenu", Mapped, "Video \"...\" menu order, -id = hidden (only when changed)", "Same as topMenu."),
    e("customBase", Mapped, "Custom look: the look it starts from (Photos)", "The Custom look is one block (customBase, customName, custom.*): built on a 1.x look it goes to 1.x's file (2.0-only parts like barShade stay in 2.0's file); built on Halo / Ink / Neutral it stays in 2.0's file and 1.x keeps its own Custom look."),
    e("customName", Mapped, "Custom look's name (My look)", "See customBase."),
    e("custom.<part>", Mapped, "Custom look parts: Dark.<colour> / Light.<colour> (58 colours), font, titleWeight, roundness, bars, seeThrough, icons, motionStyle, motionSpeed", "See customBase. Every 1.x part is a 2.0 part too (checked by appcheck)."),
    e("key.<action>", Same, "Keys of an action, k1|k2 (only when not the default)", "Same for 1.x's 58 actions. Keys for actions only 2.0 has stay in 2.0's file (1.x would drop them)."),
    e("mouse.<button>", Mapped, "back, forward, middle, double, click: an action id", "Same for 1.x's actions. A 2.0-only action stays in 2.0's file; 1.x keeps its own choice."),
    e("filter", Legacy, "Before 1.20: 0 photos+videos, 1 videos, 2 photos", "Converted to show= like 1.x does; never written, never removed from 1.x's file by 2.0."),
    e("music", Legacy, "1.20 test builds: music=0", "Converted like 1.x (show=1 when show was 0)."),
    e("speeds", Legacy, "Until 1.24: speeds in the menu", "Ignored by both."),
    e("arrows", Legacy, "1.12: arrows=0 hides the side arrows", "Read like 1.x (hides the arrows)."),
];

/// Lines only 2.0 writes (in its own file, settings-2.0.ini, never in 1.x's).
pub const ONLY2: &[(&str, &str)] = &[
    ("preloadOff", "Preload turned off (1.x gets preload=1)."),
    ("look2", "Old 2.0 betas' look line: taken as look= (Halo, Ink... kept in 2.0's file)."),
    ("glow", "Halo's glow: 0 off, 1 soft, 2 full."),
    ("glass", "The Glass slider 0-100."),
    ("haloFrosted", "Old 2.0 betas' glass switch (glass= replaced it)."),
    ("barGlass", "Old 2.0 betas' glass line."),
    ("openFade", "Windows' open fade on or off."),
    ("counter", "Ink's corner time and counter: 0 big, 1 small, 2 hidden."),
    ("shade", "Ink's dark shade behind the controls: on or off."),
    ("edgeLine", "Ink's position line: 0 always, 1 with the controls, 2 off."),
    ("sleep", "Minimized windows let go of their pictures."),
    ("gifSize", "Make GIF's long side 320 / 480 / 640."),
    ("editCard", "The on-screen edit mode's card: where it sits."),
    ("editCardSmall", "The edit mode's card folded."),
    ("infoPlace", "The Info pane where the user put it: shares of the free room (none = its corner)."),
    ("timeLeft", "The time bar's end shows what is left instead of the length."),
    ("bar.<look>.<pill>", "The bar editor's buttons per look and pill, and .at= places."),
    ("custom.barShade", "Custom look: soft shade behind see-through bars (and any colour part 1.x doesn't have)."),
    ("key.<2.0 action>", "Keys for actions 1.x doesn't have."),
    ("language", "Phase 4d (FastViewer2-languages): auto / en / nl / ru."),
];

pub fn find(key: &str) -> Option<&'static Entry> {
    let k = if key.starts_with("custom.") {
        "custom.<part>"
    } else if key.starts_with("key.") {
        "key.<action>"
    } else if key.starts_with("mouse.") {
        "mouse.<button>"
    } else {
        key
    };
    ENTRIES.iter().find(|x| x.key == k)
}

/// The table for SETTINGS-1x.md.
pub fn markdown() -> String {
    let mut out = String::new();
    out += "# Every FastViewer 1.x setting and what 2.0 does with it\n\n";
    out += "Made by `fvmig table` from `migrate\\src\\catalog.rs` (the code and this table can't differ). 1.x = 1.32.1.\n\n";
    out += "Where things are: 1.x's lines stay in **%APPDATA%\\FastViewer\\settings.ini**, written in 1.x's format and only when\n";
    out += "you change something in 2.0 (a file 1.x writes back unchanged: tested). What 1.x can't hold goes to\n";
    out += "**%APPDATA%\\FastViewer\\settings-2.0.ini** (2.0's own file; 1.x never reads it). When you later change the same\n";
    out += "setting in 1.x, the newer choice wins in 2.0 too, and 2.0's older one is kept in settings-2.0.older.ini.\n\n";
    out += "The 2.0 beta's settings (taken in once): where you left things (volume, muted, maximized, bounds, backgroundTold,\n";
    out += "miniLong, miniLeft, miniTop) follow 1.x; what 1.x can't hold (Halo, a Custom look built on Halo, 2.0's menu items and own\n";
    out += "lines) comes from the beta; every other difference is listed on 2.0's first start for you to pick, and until\n";
    out += "you do, 1.x's value counts.\n\n";
    out += "| Line | What it is (1.x default) | 2.0 | What 2.0 does |\n|---|---|---|---|\n";
    for x in ENTRIES {
        out += &format!("| `{}` | {} | **{}** | {} |\n", x.key, x.what.replace('|', "\\|"), x.fate.word(), x.two.replace('|', "\\|"));
    }
    let count = |f: Fate| ENTRIES.iter().filter(|x| x.fate == f).count();
    out += &format!(
        "\n{} lines: {} same, {} mapped, {} kept for a later phase, {} kept for 1.x only, {} old lines. Nothing is dropped: every line 2.0 doesn't use stays in 1.x's file exactly as it was.\n",
        ENTRIES.len(),
        count(Same),
        count(Mapped),
        count(Later),
        count(Only1x),
        count(Legacy)
    );
    out += "\n## Lines only 2.0 has (in settings-2.0.ini)\n\n| Line | What it is |\n|---|---|\n";
    for (k, w) in ONLY2 {
        out += &format!("| `{k}` | {w} |\n");
    }
    out += "\n## Other 1.x files\n\n";
    out += "| File | 2.0 |\n|---|---|\n";
    for (f, w) in OTHER_FILES {
        out += &format!("| {f} | {w} |\n");
    }
    out
}

pub const OTHER_FILES: &[(&str, &str)] = &[
    ("Custom look (inside settings.ini)", "One block, see customBase above. A Custom look built on a 1.x look stays as it is in 1.x; one built on Halo, Ink or Neutral lives in settings-2.0.ini."),
    (".fvlook files", "2.0 reads 1.x's files (every part, same names) and writes the same format; a 2.0 look built on Halo/Ink/Neutral opens in 1.x on Photos (1.x knows only its four looks) with 2.0-only lines left out and counted, as 1.x does for any unknown line."),
    ("positions.txt (resume places)", "Shared in place: `seconds|path`, written as 1.x does (one decimal, 300 kept, oldest first, merged with other windows' changes)."),
    ("rotations.txt (remembered turns)", "Shared in place: `degrees|size|path`, 1000 kept, the size must match."),
    ("recent.txt (welcome screen)", "Shared in place: newest first, 20 kept, UTF-8."),
    ("loudness.txt (Even out volume)", "Shared in place: 1.x's key (path|size|.NET ticks) and number format; 2.0's own measurements are kept there too, so neither measures a file twice."),
    ("tracks.txt (sound track layouts)", "Not shared: 2.0's layout says other things (sources and names, no offsets) and lives in %LOCALAPPDATA%\\FastViewer2\\tracks.txt. 1.x's file is left alone; it is a cache (0.1-0.3 s to find a layout again)."),
    ("Captions\\ (automatic captions, English)", "Shared in place by FastViewer2-captions (1.x's names and format; decided 30 Nov)."),
    ("words.jsonl (1.34: My words)", "Shared in place since 2.0.0-beta.5: one JSON line a word, 1.34's names and order; read again when another program changed it."),
    ("Add-ons (Whisper, WhisperLarge, Parakeet, Translate, Smooth, Dictionary)", "Used in place by FastViewer2-captions (installed.txt + the needed files, as 1.x checks); nothing downloaded again."),
    ("errors.txt / errors.seen", "1.x's stay where they are; 2.0's error report starts fresh (FastViewer2-system)."),
    ("playback.txt, crash.txt, Discord copies", "1.x's own logs and temp files: 2.0 neither needs nor touches them."),
];

/// Is this a line 1.x keeps when it saves (so it belongs in 1.x's file)? Unknown key.* ids and mouse.<other> are
/// not: 1.x drops them.
pub fn shared(key: &str) -> bool {
    if let Some(id) = key.strip_prefix("key.") {
        return v1::SHORTCUTS.iter().any(|(a, _)| *a == id);
    }
    v1::is_v1_key(key)
}
