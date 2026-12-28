// Settings in 1.x's settings.ini format: one `key=value` per line, invariant numbers, 0/1 switches.
//
// Every line is kept (keys 2.0 doesn't know yet, 1.x's keys, custom look lines), so a file written by 2.0 still
// gives 1.x everything back. 1.x skips keys it doesn't know (glow=, openFade=, counter=, preloadOff=), and writes
// only its own keys, so the 2.0-only keys simply fall back to their defaults after 1.x saves.
//
// Where (phase 5): 1.x's own %APPDATA%\FastViewer\settings.ini in place, plus settings-2.0.ini next to it for what
// 1.x can't hold (see "the files" below). Tests: `--settings <scratch file>`.
use std::path::PathBuf;
use std::sync::Mutex;

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub wrap: bool,
    /// 0 everything, 1 photos and videos, 2 only photos, 3 only videos, 4 only music.
    pub show: u32,
    /// 0 like File Explorer, 1 name, 2 newest first, 3 oldest first.
    pub order: u32,
    /// Files loaded ahead each way: 0 (off) .. 3. 1.x knows 1..3: `preload=` keeps 1..3, `preloadOff=1` means 0.
    pub preload: u32,
    pub confirm_delete: bool,
    pub wheel_zooms: bool,
    /// Small photos at actual size (else fit to window).
    pub actual_size: bool,
    pub hide_delay: f32,
    pub slide_seconds: u32,
    pub save_rotation: bool,
    pub pinned: bool,
    pub tips: bool,
    pub keep_ready: bool,
    /// The one-time "ready in the background" notice was shown (1.x's key).
    pub background_told: bool,
    /// "Auto" / "Full" / "Reduced" / "Off" (1.x: Auto, On, Reduced, Off).
    pub animations: String,
    /// 2.0 looks: "Halo", "Ink", "Neutral" (1.x's looks come in phase 3).
    pub look: String,
    /// Dark or light (looks that have both): 0 like Windows, 1 dark, 2 light (1.x's lookMode= Auto / Dark / Light).
    pub look_mode: u32,
    /// The app's language (4d): auto (like Windows) / en / nl / ru (fvlang::Choice). 1.x ignores the line.
    pub language: String,
    /// Halo's glow: 0 Off, 1 Soft, 2 Full.
    pub glow: u32,
    /// Halo's bars: clear (almost fully see-through, the default since the user chose it, 28 Nov) or frosted.
    /// Line `haloFrosted=1` (a new key: the first build's barGlass=0 was written for everyone, not chosen).
    pub clear_glass: bool,
    /// The Glass slider (Settings > Appearance): 0 = fully clear, 1 = fully frosted (the blurred picture under the
    /// glass). `glass=0..100`; an old `haloFrosted=` line maps to its two ends (1 Dec 2026).
    pub glass: f32,
    /// Windows' window-open fade (DWM transition): on = like every app; off = the picture shows ~200 ms sooner.
    pub open_fade: bool,
    /// Ink's corner time and counter: 0 Big, 1 Small, 2 Hidden.
    pub counter: u32,
    /// Ink: the dark shade behind the controls (28 Dec 2026, asked by the user). Off = none at all, the video's dim too.
    pub shade: bool,
    /// Ink's position line along the bottom edge: 0 always, 1 with the controls (fades with them), 2 off.
    pub edge_line: u32,
    /// Windows that are minimized or hidden let go of their pictures (and load them again when shown).
    pub sleep: bool,
    /// Settings > About > Keep a health log (FastViewer2-health; on by default, never leaves the PC).
    pub health_log: bool,
    pub maximized: bool,
    /// Window bounds in DIPs (WPF Rect "x,y,w,h").
    pub bounds: Option<(f64, f64, f64, f64)>,
    // ---- the player (1.x's keys)
    /// 0..2 (over 1 = louder than the file, FastViewer's own gain + limiter).
    pub volume: f32,
    pub muted: bool,
    /// Repeat (loop=).
    pub repeat: bool,
    /// Same pitch at any speed (speedPitch=1 means the old way: the pitch moves with the speed).
    pub keep_pitch: bool,
    pub skip_back: u32,
    pub skip_forward: u32,
    pub autoplay: bool,
    pub resume: bool,
    pub play_next: bool,
    pub even_volume: bool,
    /// A speaker in the mini player (1.x's miniVolume=, off by default): click mutes, the wheel changes the volume.
    pub mini_volume: bool,
    /// Several sound tracks: 0 = everything (the clip's own mix), k = only the k-th source (1.x's soundChoice).
    pub sound_choice: u32,
    /// Sound volume per source in percent (1.x soundVol=150,50; missing = 100): what "everything" plays, and saving.
    pub sound_vol: Vec<u32>,
    /// The trim bar's Sound > "Keep the tracks separate" (1.x soundMix=0; default: mixed into one).
    pub sound_separate: bool,
    /// Send to Discord's size in MB (1.x discordMb=: 10, 20, 50, 500).
    pub discord_mb: u32,
    /// Make GIF's long side (320, 480, 640).
    pub gif_px: u32,
    /// Saving at another speed keeps that speed (1.x keepSpeed=).
    pub keep_speed: bool,
    /// Send to Discord draws the captions into the video (1.x discordBurn=, off at first).
    pub discord_burn: bool,
    /// Mouse buttons on the picture: (button, action) for back, forward, middle, double, click (1.x's ids).
    pub mouse: Vec<(String, String)>,
    pub mini_long: f64,
    pub mini_left: Option<f64>,
    pub mini_top: Option<f64>,
    // ---- browsing (1.x's keys)
    /// Grid tiles: 0 Small, 1 Medium, 2 Large.
    pub grid_size: u32,
    /// File names under the grid's tiles.
    pub grid_names: bool,
    /// 0 folder order, 1 name, 2 newest, 3 oldest, 4 largest, 5 smallest, 6 longest, 7 shortest.
    pub grid_sort: u32,
    /// The thumbnail strip under the picture.
    pub strip: bool,
    /// The play button in the middle of a video: 0 show, 1 only when paused, 2 hide (1.x's centerPlay).
    pub center_play: u32,
    /// 1.x's dim=: the video dims slightly while the controls show (on by default).
    pub dim: bool,
    /// 1.x's fadePaused=: the controls fade on a paused video too (off: they stay while it is paused).
    pub fade_paused: bool,
    /// 1.x's fileTransition=Crossfade (phase 5): the old file fades out over the new one (off by default).
    pub crossfade: bool,
    /// Every line as read, in order (unknown keys survive a save).
    lines: Vec<(String, String)>,
}

impl Default for Settings {
    fn default() -> Settings {
        Settings {
            wrap: true,
            show: 0,
            order: 0,
            preload: 2,
            confirm_delete: true,
            wheel_zooms: false,
            actual_size: false,
            hide_delay: 2.5,
            slide_seconds: 4,
            save_rotation: false,
            pinned: false,
            tips: true,
            keep_ready: true,
            background_told: false,
            animations: "Auto".into(),
            look: "Halo".into(),
            look_mode: 0,
            language: "auto".into(),
            glow: 1,
            clear_glass: true,
            glass: 0.0,
            open_fade: true,
            counter: 0,
            shade: true,
            edge_line: 1,
            sleep: true,
            health_log: true,
            maximized: false,
            bounds: None,
            volume: 0.8,
            muted: false,
            repeat: false,
            keep_pitch: true,
            skip_back: 10,
            skip_forward: 30,
            autoplay: true,
            resume: true,
            play_next: false,
            even_volume: true,
            mini_volume: false,
            sound_choice: 0,
            sound_vol: Vec::new(),
            sound_separate: false,
            discord_mb: 20,
            gif_px: 480,
            keep_speed: true,
            discord_burn: false,
            mouse: [("back", "previous"), ("forward", "next"), ("middle", "none"), ("double", "fullscreen"), ("click", "play")].iter().map(|(a, b)| (a.to_string(), b.to_string())).collect(),
            mini_long: 480.0,
            mini_left: None,
            mini_top: None,
            grid_size: 1,
            grid_names: false,
            grid_sort: 0,
            strip: false,
            center_play: 0,
            dim: true,
            fade_paused: false,
            crossfade: false,
            lines: Vec::new(),
        }
    }
}

fn num(v: &str) -> Option<f64> {
    v.trim().parse::<f64>().ok().filter(|x| x.is_finite())
}
fn clampu(v: &str, lo: u32, hi: u32, d: u32) -> u32 {
    num(v).map(|x| (x.round() as i64).clamp(lo as i64, hi as i64) as u32).unwrap_or(d)
}

impl Settings {
    /// Reads a file; bad lines are skipped and values kept in range (a damaged file never stops FastViewer).
    pub fn parse(text: &str) -> Settings {
        let mut s = Settings::default();
        let mut preload_off = false;
        let mut look2 = false;
        for line in text.lines() {
            let Some((k, v)) = line.split_once('=') else { continue };
            let (k, v) = (k.trim(), v.trim());
            if k.is_empty() {
                continue;
            }
            s.lines.retain(|(a, _)| a != k);
            s.lines.push((k.to_string(), v.to_string()));
            match k {
                "wrap" => s.wrap = v == "1",
                "show" => s.show = clampu(v, 0, 4, 0),
                "filter" => s.show = [0, 3, 2][clampu(v, 0, 2, 0) as usize],
                "order" => s.order = clampu(v, 0, 3, 0),
                "preload" => s.preload = clampu(v, 1, 3, 2),
                "preloadOff" => preload_off = v == "1",
                "confirmDelete" => s.confirm_delete = v == "1",
                "wheelZooms" => s.wheel_zooms = v == "1",
                "actualSize" => s.actual_size = v == "1",
                "hideDelay" => s.hide_delay = num(v).map(|x| x.clamp(0.0, 60.0) as f32).unwrap_or(2.5),
                "slideSeconds" => s.slide_seconds = clampu(v, 1, 60, 4),
                "saveRotation" => s.save_rotation = v == "1",
                "pinned" => s.pinned = v == "1",
                "tips" => s.tips = v != "0",
                "keepReady" => s.keep_ready = v == "1",
                "backgroundTold" => s.background_told = v == "1",
                "animations" => s.animations = if ["Auto", "On", "Full", "Reduced", "Off"].contains(&v) { v.to_string() } else { "Auto".into() },
                "look2" => {
                    if let Some(l) = crate::theme::LookId::try_parse(v) {
                        s.look = l.id().to_string();
                        look2 = true;
                    }
                }
                // 1.x's look (Photos / Clean / Glass / Midnight / Custom): used until 2.0 has its own choice
                "look" if !look2 => {
                    if let Some(l) = crate::theme::LookId::try_parse(v) {
                        s.look = l.id().to_string();
                    }
                }
                "language" => s.language = fvlang::Choice::parse(v).value().to_string(),
                "lookMode" => s.look_mode = match v { "Dark" => 1, "Light" => 2, _ => 0 },
                "glow" => s.glow = clampu(v, 0, 2, 1),
                "haloFrosted" => {
                    s.clear_glass = v != "1";
                    s.glass = if v == "1" { 1.0 } else { 0.0 };
                }
                "glass" => {
                    // (finite only: "nan" parses as a number and a clamp keeps it; final check, 20 Dec)
                    if let Some(g) = num(v).map(|g| g as f32) {
                        s.glass = (g / 100.0).clamp(0.0, 1.0);
                        s.clear_glass = s.glass < 0.5;
                    }
                }
                "openFade" => s.open_fade = v != "0",
                "counter" => s.counter = clampu(v, 0, 2, 0),
                "shade" => s.shade = v != "0",
                "edgeLine" => s.edge_line = clampu(v, 0, 2, 1),
                "sleep" => s.sleep = v != "0",
                "healthLog" => s.health_log = v != "0",
                "maximized" => s.maximized = v == "1",
                "volume" => s.volume = num(v).map(|x| x.clamp(0.0, 2.0) as f32).unwrap_or(0.8),
                "muted" => s.muted = v == "1",
                "loop" => s.repeat = v == "1",
                "speedPitch" => s.keep_pitch = v != "1",
                "skipBack" => s.skip_back = clampu(v, 1, 600, 10),
                "skipForward" => s.skip_forward = clampu(v, 1, 600, 30),
                "autoplay" => s.autoplay = v == "1",
                "resume" => s.resume = v == "1",
                "playNext" => s.play_next = v == "1",
                "evenVolume" => s.even_volume = v != "0",
                "miniVolume" => s.mini_volume = v == "1",
                "soundChoice" => s.sound_choice = clampu(v, 0, 16, 0),
                "soundMix" => s.sound_separate = v == "0",
                "discordMb" => s.discord_mb = [20u32, 50, 500].into_iter().find(|m| m.to_string() == v).unwrap_or(20),
                "gifSize" => s.gif_px = [320u32, 480, 640].into_iter().find(|m| m.to_string() == v).unwrap_or(480),
                "keepSpeed" => s.keep_speed = v != "0",
                "discordBurn" => s.discord_burn = v == "1",
                // (2.0.0 final check: an entry that is no number keeps its place as 100; left out, every later
                // sound track got its neighbour's volume)
                // (an empty line stays empty: read as one "100" it was written back into 1.x's file as soundVol=100
                // by merely opening and closing 2.0; found by the settings checker, 20 Dec 2026)
                "soundVol" => s.sound_vol = if v.trim().is_empty() { Vec::new() } else { v.split(',').map(|x| x.trim().parse::<u32>().unwrap_or(100).min(200)).take(16).collect() },
                "miniLong" => s.mini_long = num(v).map(|x| x.clamp(120.0, 4000.0)).unwrap_or(480.0),
                "gridSize" => s.grid_size = clampu(v, 0, 2, 1),
                "gridNames" => s.grid_names = v == "1",
                "gridSort" => s.grid_sort = clampu(v, 0, 7, 0),
                "strip" => s.strip = v == "1",
                "centerPlay" => s.center_play = clampu(v, 0, 2, 0),
                "dim" => s.dim = v != "0",
                "fadePaused" => s.fade_paused = v == "1",
                "fileTransition" => s.crossfade = v.eq_ignore_ascii_case("Crossfade"),
                "miniLeft" => s.mini_left = num(v),
                "miniTop" => s.mini_top = num(v),
                _ if k.starts_with("mouse.") => {
                    let b = &k[6..];
                    if let Some(m) = s.mouse.iter_mut().find(|(x, _)| x == b) {
                        m.1 = v.to_string();
                    }
                }
                "bounds" => {
                    // (four numbers and nothing else: with a bad entry left out, five gave a shifted place)
                    let p: Vec<f64> = v.split(',').filter_map(num).collect();
                    if p.len() == 4 && v.split(',').count() == 4 && p[2] >= 200.0 && p[3] >= 150.0 {
                        s.bounds = Some((p[0], p[1], p[2], p[3]));
                    }
                }
                _ => {}
            }
        }
        if preload_off {
            s.preload = 0;
        }
        s
    }

    /// The file's text: every line read, with the known keys set to the current values (new keys at the end).
    pub fn text(&self) -> String {
        let b = |x: bool| if x { "1" } else { "0" }.to_string();
        let mut known: Vec<(&str, String)> = vec![
            ("maximized", b(self.maximized)),
            ("wrap", b(self.wrap)),
            ("show", self.show.to_string()),
            ("order", self.order.to_string()),
            ("preload", self.preload.max(1).to_string()),
            ("preloadOff", b(self.preload == 0)),
            ("confirmDelete", b(self.confirm_delete)),
            ("wheelZooms", b(self.wheel_zooms)),
            ("actualSize", b(self.actual_size)),
            ("hideDelay", fmt_num(self.hide_delay as f64)),
            ("slideSeconds", self.slide_seconds.to_string()),
            ("saveRotation", b(self.save_rotation)),
            ("pinned", b(self.pinned)),
            ("tips", b(self.tips)),
            ("keepReady", b(self.keep_ready)),
            ("backgroundTold", b(self.background_told)),
            ("animations", self.animations.clone()),
            ("look2", self.look.clone()),
            ("lookMode", ["Auto", "Dark", "Light"][self.look_mode.min(2) as usize].to_string()),
            ("language", self.language.clone()),
            ("glow", self.glow.to_string()),
            ("haloFrosted", b(self.glass >= 0.5)),
            ("glass", format!("{}", (self.glass * 100.0).round() as i32)),
            ("openFade", b(self.open_fade)),
            ("counter", self.counter.to_string()),
            ("shade", b(self.shade)),
            ("edgeLine", self.edge_line.to_string()),
            ("sleep", b(self.sleep)),
            ("healthLog", b(self.health_log)),
            ("volume", fmt_num((self.volume as f64 * 100.0).round() / 100.0)),
            ("muted", b(self.muted)),
            ("loop", b(self.repeat)),
            ("speedPitch", b(!self.keep_pitch)),
            ("skipBack", self.skip_back.to_string()),
            ("skipForward", self.skip_forward.to_string()),
            ("autoplay", b(self.autoplay)),
            ("resume", b(self.resume)),
            ("playNext", b(self.play_next)),
            ("evenVolume", b(self.even_volume)),
            ("miniVolume", b(self.mini_volume)),
            ("soundChoice", self.sound_choice.to_string()),
            ("soundMix", b(!self.sound_separate)),
            ("discordMb", self.discord_mb.to_string()),
            ("gifSize", self.gif_px.to_string()),
            ("keepSpeed", b(self.keep_speed)),
            ("discordBurn", b(self.discord_burn)),
            ("soundVol", self.sound_vol.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",")),
            ("miniLong", fmt_num(self.mini_long.round())),
            ("gridSize", self.grid_size.to_string()),
            ("gridNames", b(self.grid_names)),
            ("gridSort", self.grid_sort.to_string()),
            ("strip", b(self.strip)),
            ("centerPlay", self.center_play.to_string()),
            ("dim", b(self.dim)),
            ("fadePaused", b(self.fade_paused)),
            ("fileTransition", (if self.crossfade { "Crossfade" } else { "None" }).to_string()),
        ];
        for (k, v) in &self.mouse {
            let key: &str = match k.as_str() {
                "back" => "mouse.back",
                "forward" => "mouse.forward",
                "middle" => "mouse.middle",
                "double" => "mouse.double",
                _ => "mouse.click",
            };
            known.push((key, v.clone()));
        }
        if let (Some(l), Some(t)) = (self.mini_left, self.mini_top) {
            known.push(("miniLeft", fmt_num(l.round())));
            known.push(("miniTop", fmt_num(t.round())));
        }
        if let Some((x, y, w, h)) = self.bounds {
            known.push(("bounds", format!("{},{},{},{}", fmt_num(x), fmt_num(y), fmt_num(w), fmt_num(h))));
        }
        let mut out = String::new();
        let mut done = Vec::new();
        for (k, v) in &self.lines {
            if k == "filter" || k == "music" {
                continue; // old 1.x lines, replaced by show=
            }
            match known.iter().find(|(a, _)| a == k) {
                Some((_, nv)) => {
                    out += &format!("{k}={nv}\r\n");
                    done.push(k.clone());
                }
                None => out += &format!("{k}={v}\r\n"),
            }
        }
        for (k, v) in &known {
            if !done.iter().any(|d| d == k) {
                out += &format!("{k}={v}\r\n");
            }
        }
        out
    }
}

fn fmt_num(x: f64) -> String {
    let s = format!("{x}");
    s
}

// ---------------------------------------------------------------------------------------------------- the files
//
// Phase 5 (15 Dec 2026): 2.0 shares FastViewer 1.x's files in place (FastViewer2-migrate's `fvmigrate::store`):
//   %APPDATA%\FastViewer\settings.ini       1.x's file: 2.0 writes only the lines the user changed in 2.0, in 1.x's
//                                           format; every other byte stays as 1.x wrote it;
//   %APPDATA%\FastViewer\settings-2.0.ini   2.0's own lines and the 2.0 values 1.x can't hold (look=Halo, glow=...).
// A 2.0 beta's %APPDATA%\FastViewer2\settings.ini is taken in once (the user's rule, 6 Dec: where things were left
// follows 1.x, the rest is asked on the first-start card: `beta_choices` / `settle_beta`).
// Each window thread keeps the settings text it was last given (BASE): a save hands the store only what that window
// changed since, put on top of the files as they are now, so two windows never undo each other's changes.
use fvmigrate::store::{Paths, Store};

static PATHS: Mutex<Option<Paths>> = Mutex::new(None);
static STORE: Mutex<Option<Store>> = Mutex::new(None);

thread_local! {
    /// This window's settings text as it was last given or saved (2.0's own `text()` format).
    static BASE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Where the files are (decided once): `--settings <file>` (tests: a scratch settings.ini; settings-2.0.ini goes next
/// to it, `--beta-settings <file>` plays a 2.0 beta's file), a test without it a temp folder, else the real places.
pub fn paths() -> Paths {
    let mut g = PATHS.lock().unwrap();
    if let Some(p) = g.as_ref() {
        return p.clone();
    }
    let p = match crate::util::arg("--settings") {
        Some(f) => {
            let f = PathBuf::from(f);
            let d = f.parent().map(|d| d.to_path_buf()).unwrap_or_default();
            let mut p = Paths::in_folder(&d);
            p.v1 = f;
            p.beta = crate::util::arg("--beta-settings").map(PathBuf::from);
            p
        }
        // a test run never reads or writes the user's own files, even when a script forgot `--settings` (13 Dec 2026)
        None if crate::util::arg("--test").is_some() => Paths::in_folder(&std::env::temp_dir().join(format!("FastViewer2-test-{}", std::process::id()))),
        None => Paths::real(),
    };
    *g = Some(p.clone());
    p
}

/// 1.x's settings file (shown on Settings > About; orders.txt lives next to it).
pub fn path() -> PathBuf {
    paths().v1
}

fn flush_log(st: &mut Store) {
    for l in st.log.drain(..) {
        crate::util::log(&format!("settings: {l}"));
    }
}

/// The store (opened at the first use: this is where a beta's settings and lists are taken in, once).
fn with_store<R>(f: impl FnOnce(&mut Store) -> R) -> R {
    let mut g = STORE.lock().unwrap();
    if g.is_none() {
        let p = paths();
        let t0 = std::time::Instant::now();
        // no 1.x file, no 2.0 file, no beta's: a brand-new user gets 2.0's own default look (Halo, as decided). The
        // store fills lines 1.x's file lacks with 1.x's usual values (look=Photos among them, so 2.0 means what 1.x
        // means for a 1.x user), so the choice is written once. READINESS B5, 19 Dec 2026.
        let new_user = !p.v1.exists() && !p.own.exists() && p.beta.as_ref().is_none_or(|b| !b.exists());
        let mut st = Store::open(p.clone());
        if st.took_in_beta {
            take_in_beta_lists(&p);
        }
        if new_user && st.loaded && !crate::util::flag("--new-user-old") {
            let raw = st.text();
            let cur = Settings::parse(&raw);
            let want = Settings::default().look;
            if cur.look != want {
                let mut s = cur.clone();
                s.look = want;
                match st.save(&three_way(&cur.text(), &s.text(), &raw)) {
                    Ok(sv) => crate::util::log(&format!("settings: a new user: 2.0's own look written ({:?})", sv.own_lines)),
                    Err(e) => crate::util::log(&format!("settings: a new user: couldn't write the look ({e})")),
                }
            }
        }
        flush_log(&mut st);
        crate::util::log(&format!("settings: opened {} (+ settings-2.0.ini) in {:.1} ms", p.v1.display(), t0.elapsed().as_secs_f64() * 1000.0));
        *g = Some(st);
    }
    let st = g.as_mut().unwrap();
    let r = f(st);
    flush_log(st);
    r
}

/// The beta's places, turns, recent files, loudness and folder orders join 1.x's lists (once, with its settings).
fn take_in_beta_lists(p: &Paths) {
    let (Some(beta_dir), Some(v1_dir)) = (p.beta.as_ref().and_then(|b| b.parent()), p.v1.parent()) else { return };
    for l in fvmigrate::lists::take_in_beta(beta_dir, v1_dir) {
        crate::util::log(&format!("settings: {l}"));
    }
    // 2.0's own remembered File Explorer orders (orders.txt) move next to the settings
    let (bo, vo) = (beta_dir.join("orders.txt"), v1_dir.join("orders.txt"));
    if bo.exists() && !vo.exists() {
        let _ = std::fs::copy(&bo, &vo);
    }
    if crate::util::arg("--settings").is_none() {
        let beta_loud = std::env::var_os("LOCALAPPDATA").map(|d| PathBuf::from(d).join("FastViewer2").join("loudness.txt"));
        if let Some(b) = beta_loud {
            match fvmigrate::loudness::take_in_beta(&b, &fvmigrate::loudness::file()) {
                Ok(n) => crate::util::log(&format!("settings: loudness: {n} taken in from the beta")),
                Err(e) => crate::util::log(&format!("settings: loudness: couldn't take the beta's in: {e}")),
            }
        }
    }
}

/// When either settings file last changed (another window's or 1.x's save shows as a new stamp).
pub fn stamp() -> Option<std::time::SystemTime> {
    let p = paths();
    let t = |f: &std::path::Path| std::fs::metadata(f).and_then(|m| m.modified()).ok();
    match (t(&p.v1), t(&p.own)) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    }
}

/// A stamp no file has: the window's next look (Viewer::sync) takes the files' settings over.
fn stale_stamp() -> Option<std::time::SystemTime> {
    Some(std::time::UNIX_EPOCH)
}

/// Reads the settings (the usual values where nothing is written). Also returns the files' stamp (to notice other
/// windows' saves). Settings that can't be read give the usual values; this window's saves then only add what it
/// changed (never the usual values over the files).
pub fn load() -> (Settings, Option<std::time::SystemTime>) {
    load_how(true)
}

/// A window's first read.
pub fn load_start() -> (Settings, Option<std::time::SystemTime>) {
    load_how(true)
}

/// `load` without waiting for files that can't be read (on the window's own thread, e.g. when it is activated).
pub fn load_now() -> (Settings, Option<std::time::SystemTime>) {
    load_how(false)
}

/// The files' settings, or None while they can't be read (closing a window: never the usual values instead).
pub fn try_load() -> Option<Settings> {
    let (s, t) = load_how(true);
    if t == stale_stamp() { None } else { Some(s) }
}

fn load_how(patient: bool) -> (Settings, Option<std::time::SystemTime>) {
    let mut tries = 0;
    let t0 = std::time::Instant::now();
    loop {
        let got = with_store(|st| {
            if !st.loaded || st.changed_on_disk() {
                st.reload();
            }
            st.loaded.then(|| Settings::parse(&st.text()))
        });
        match got {
            Some(s) => {
                BASE.with(|b| *b.borrow_mut() = Some(s.text()));
                return (s, stamp());
            }
            None => {
                tries += 1;
                // (READINESS S10: 30 tries of a file that can't be read took about 11 s before the window opened;
                // 1.x's own writes take far less than 1.5 s. `--settings-wait-old`: the 30 tries, the test's control.)
                let waited = t0.elapsed().as_secs_f64();
                let enough = if crate::util::flag("--settings-wait-old") { tries >= 30 } else { tries >= 30 || waited >= 1.5 };
                if !patient || enough {
                    crate::util::log("settings: can't read the settings files; this window starts from the usual values and only adds what it changes");
                    let d = Settings::default();
                    BASE.with(|b| {
                        let mut b = b.borrow_mut();
                        if b.is_none() {
                            *b = Some(d.text());
                        }
                    });
                    return (d, stale_stamp());
                }
                std::thread::sleep(std::time::Duration::from_millis(50));
            }
        }
    }
}

/// Kept for Viewer::sync (the store tells by itself when the files can be read again).
pub fn taken_over() {}

fn pairs(t: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for l in t.lines() {
        if let Some((k, v)) = l.split_once('=') {
            match out.iter_mut().find(|(a, _)| a == k) {
                Some(e) => e.1 = v.to_string(),
                None => out.push((k.to_string(), v.to_string())),
            }
        }
    }
    out
}

/// `cur` with what changed from `base` to `new` put on top, key by key (a line the window dropped is dropped).
pub fn three_way(base: &str, new: &str, cur: &str) -> String {
    let (b, n) = (pairs(base), pairs(new));
    let mut out = pairs(cur);
    let get = |l: &[(String, String)], k: &str| l.iter().find(|(a, _)| a == k).map(|(_, v)| v.clone());
    for (k, v) in &n {
        if get(&b, k).as_deref() != Some(v.as_str()) {
            match out.iter_mut().find(|(a, _)| a == k) {
                Some(e) => e.1 = v.clone(),
                None => out.push((k.clone(), v.clone())),
            }
        }
    }
    for (k, _) in &b {
        if get(&n, k).is_none() {
            out.retain(|(a, _)| a != k);
        }
    }
    out.iter().map(|(k, v)| format!("{k}={v}\r\n")).collect()
}

/// Saves what this window changed (1.x's lines into 1.x's file, the rest into settings-2.0.ini). Returns the new
/// stamp, or a stale one when the files held more than this window had (its next sync takes them over), or None.
/// Whether the last `save` (or `settle_beta`) on this thread couldn't write (READINESS S10: said once, not hidden).
pub fn last_save_failed() -> bool {
    SAVE_FAILED.with(|f| f.get())
}
thread_local! { static SAVE_FAILED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) }; }

pub fn save(s: &Settings) -> Option<std::time::SystemTime> {
    SAVE_FAILED.with(|f| f.set(false));
    let new = s.text();
    let r = with_store(|st| {
        if !st.loaded || st.changed_on_disk() {
            st.reload();
        }
        if !st.loaded {
            crate::util::log("settings: still can't read the settings files: not saved (nothing written over them)");
            SAVE_FAILED.with(|f| f.set(true));
            return None;
        }
        let raw = st.text();
        let cur = Settings::parse(&raw).text();
        let base = BASE.with(|b| b.borrow().clone()).unwrap_or_else(|| cur.clone());
        let merged = if base == cur { new.clone() } else { Settings::parse(&three_way(&base, &new, &cur)).text() };
        // the store gets the files' own lines with only what really changed put on them: 2.0's usual values for
        // lines the files don't have (glow=1, loop=0...) and 2.0's way of writing a value (an unreadable
        // volume=abc read as 0.8) are no change, so they are never written (phase 5's migrate.ps1 caught both)
        let to_store = three_way(&cur, &merged, &raw);
        match st.save(&to_store) {
            Ok(sv) => {
                if !sv.v1_lines.is_empty() || !sv.own_lines.is_empty() {
                    crate::util::log(&format!("settings: saved: 1.x's file {:?}, 2.0's {:?}", sv.v1_lines, sv.own_lines));
                }
                // what THIS window has now, not `merged`: with another window's values in there, this window's next save saw its
                // own older ones as changes and wrote them over the other window's (B1; and over ALL of the user's, when
                // the file couldn't be read at the start: second code review, 27 Dec 2026)
                BASE.with(|b| *b.borrow_mut() = Some(if crate::util::flag("--base-old") { merged.clone() } else { new.clone() }));
                Some(merged != new)
            }
            Err(e) => {
                crate::util::log(&format!("settings: could not save: {e}"));
                SAVE_FAILED.with(|f| f.set(true));
                None
            }
        }
    });
    match r {
        Some(false) => stamp(),
        Some(true) => stale_stamp(),
        None => None,
    }
}

/// The settings the 2.0 beta and 1.x disagreed on, not chosen yet (the first-start card; empty: no card).
pub fn beta_choices() -> Vec<fvmigrate::store::BetaChoice> {
    with_store(|st| st.beta_choices(Some(&Settings::default().text())))
}

/// The user's answer on the first-start card: the beta values of `take` count from now on, the rest stays 1.x's.
/// Returns the new settings (the window takes them like another window's save).
pub fn settle_beta(take: &[&str]) -> Option<Settings> {
    let r = with_store(|st| st.settle_beta(take));
    match r {
        Ok(t) => {
            let s = Settings::parse(&t);
            BASE.with(|b| *b.borrow_mut() = Some(s.text()));
            Some(s)
        }
        Err(e) => {
            crate::util::log(&format!("settings: couldn't keep the card's answer: {e}"));
            SAVE_FAILED.with(|f| f.set(true));
            None
        }
    }
}

/// Sets (`Some`) or removes (`None`) one line of 1.x's settings.ini, every other byte kept (wentBackFrom= around
/// "Go back to 1.x"). Returns the old value; `None` when nothing could be written (no file, or not byte-safe).
pub fn set_v1_line(key: &str, value: Option<&str>) -> Option<Option<String>> {
    match with_store(|st| st.set_v1_line(key, value)) {
        Ok(Some((old, _))) => Some(old),
        Ok(None) => {
            crate::util::log(&format!("settings: {key} not written: 1.x's file can't be kept byte for byte"));
            None
        }
        Err(e) => {
            crate::util::log(&format!("settings: {key} not written: {e}"));
            None
        }
    }
}

/// Tests: both files' lines (1.x's file, then 2.0's own without its "1x." shadows).
pub fn all_text() -> String {
    let p = paths();
    let mut t = std::fs::read_to_string(&p.v1).unwrap_or_default();
    for l in std::fs::read_to_string(&p.own).unwrap_or_default().lines() {
        if !l.starts_with("1x.") && !l.starts_with('#') {
            t += l;
            t += "\r\n";
        }
    }
    t
}

/// Test: 1.x lines survive, values are clamped, a bad file still loads.
pub fn self_test() -> Vec<String> {
    let mut out = Vec::new();
    let src = "volume=0.8\r\nmuted=0\r\nlook=Custom\r\ncustomName=Sample\r\npreload=9\r\norder=2\r\nfilter=1\r\nhideDelay=abc\r\nbounds=10,20,1100,700\r\nkey.Next=Right,Space\r\nnonsense\r\n=x\r\n";
    let s = Settings::parse(src);
    out.push(format!("parse: preload={} (clamped from 9) order={} show={} (from old filter=1) hideDelay={} bounds={:?}", s.preload, s.order, s.show, s.hide_delay, s.bounds));
    let t = s.text();
    let keep = ["volume=0.8", "muted=0", "look=Custom", "customName=Sample", "key.Next=Right,Space"].iter().all(|l| t.contains(l));
    out.push(format!("1.x lines kept: {keep}; old filter= dropped: {}", !t.contains("filter=")));
    let mut s2 = Settings::parse(&t);
    s2.preload = 0;
    let t2 = s2.text();
    let s3 = Settings::parse(&t2);
    out.push(format!("preload off round trip: {} (file says preload={} for 1.x, preloadOff=1: {})", s3.preload, if t2.contains("preload=1") { 1 } else { -1 }, t2.contains("preloadOff=1")));
    out.push(format!("round trip equal: {}", Settings::parse(&s.text()) == Settings::parse(&Settings::parse(&s.text()).text())));
    out
}

impl Settings {
    /// A line as read (keys 2.0 has no field for yet, e.g. the bar editor's `bar.<look>.<pill>=`).
    pub fn line(&self, k: &str) -> Option<&str> {
        self.lines.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
    }
    /// Lines whose key starts with `prefix`: (key without the prefix, value), in file order.
    pub fn lines_with_prefix<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> + 'a {
        self.lines.iter().filter_map(move |(k, v)| k.strip_prefix(prefix).map(|r| (r, v.as_str())))
    }
    pub fn remove_prefix(&mut self, prefix: &str) {
        self.lines.retain(|(k, _)| !k.starts_with(prefix));
    }
    /// Sets a line 2.0 keeps as text (Custom look lines, bar lines): replaced in place, else added at the end.
    pub fn set_line(&mut self, k: &str, v: &str) {
        match self.lines.iter_mut().find(|(a, _)| a == k) {
            Some(e) => e.1 = v.to_string(),
            None => self.lines.push((k.to_string(), v.to_string())),
        }
    }
    pub fn remove_line(&mut self, k: &str) {
        self.lines.retain(|(a, _)| a != k);
    }
}

#[cfg(test)]
mod final_check_tests {
    use super::*;
    /// 2.0.0 final check: odd values typed into settings.ini.
    #[test]
    fn odd_values() {
        let s = Settings::parse("soundVol=50,x,70\nbounds=10,20,x,800,600\nglass=nan\n");
        assert_eq!(s.sound_vol, vec![50, 100, 70]);
        assert_eq!(s.bounds, None);
        assert!(s.glass.is_finite());
        let s = Settings::parse("bounds=10,20,800,600\n");
        assert_eq!(s.bounds, Some((10.0, 20.0, 800.0, 600.0)));
    }
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
#[cfg(test)]
pub(crate) mod s2_lists {
    use super::*;

    pub(crate) fn use_folder(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join("fv-review2").join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        *PATHS.lock().unwrap() = Some(Paths::in_folder(&d));
        *STORE.lock().unwrap() = None;
        BASE.with(|b| *b.borrow_mut() = None);
        assert!(path().starts_with(std::env::temp_dir()));
        d
    }

    /// B1: window A (this thread) is not activated between its two saves; window B (the other thread) saved before them.
    #[test]
    fn b1_a_second_save_keeps_the_other_windows_change() {
        let d = use_folder("b1");
        std::fs::write(d.join("settings.ini"), "volume=0.5\r\nlook=Photos\r\norder=0\r\n").unwrap();
        let (mut a, _) = load();
        std::thread::spawn(|| {
            let (mut b, _) = load();
            b.order = 2;
            b.look = "Clean".into();
            save(&b);
        })
        .join()
        .unwrap();
        a.volume = 0.6;
        save(&a);
        assert!(all_text().contains("order=2"), "one save is merged (passes now)");
        a.volume = 0.7;
        save(&a);
        let t = all_text();
        assert!(t.contains("volume=0.7") && t.contains("order=2") && t.contains("look=Clean"), "{t}");
    }

    /// B1, the worst of it: a Custom look just made in window B is deleted from the files.
    #[test]
    fn b1_a_second_save_keeps_the_other_windows_custom_look() {
        let d = use_folder("b1c");
        std::fs::write(d.join("settings.ini"), "volume=0.5\r\nlook=Photos\r\n").unwrap();
        let (mut a, _) = load();
        std::thread::spawn(|| {
            let (mut b, _) = load();
            b.look = "Custom".into();
            b.set_line("customBase", "Halo");
            b.set_line("customName", "Mine");
            b.set_line("custom.Dark.PanelBg", "#FF0000");
            save(&b);
        })
        .join()
        .unwrap();
        a.volume = 0.6;
        save(&a);
        a.volume = 0.7;
        save(&a);
        let t = all_text();
        assert!(t.contains("customBase=Halo") && t.contains("custom.Dark.PanelBg=#FF0000"), "{t}");
    }

    /// NEW-1: settings.ini held by another program during the start (over 1.5 s), free again afterwards; ONE window.
    #[test]
    fn new1_a_start_with_a_held_file_never_resets_everything() {
        use std::os::windows::fs::OpenOptionsExt;
        let d = use_folder("new1");
        let f = d.join("settings.ini");
        std::fs::write(&f, "volume=0.5\r\nlook=Clean\r\norder=2\r\nconfirmDelete=0\r\nskipBack=30\r\n").unwrap();
        let held = std::fs::OpenOptions::new().read(true).share_mode(0).open(&f).unwrap();
        let (mut a, t) = load_start();
        assert_eq!(t, stale_stamp(), "the file could not be read");
        drop(held);
        a.volume = 0.6;
        save(&a);
        assert!(all_text().contains("order=2"), "the first save only adds the volume (passes now)");
        a.volume = 0.7;
        save(&a);
        let t = std::fs::read_to_string(&f).unwrap();
        assert!(t.contains("order=2") && t.contains("confirmDelete=0") && t.contains("skipBack=30") && t.contains("look=Clean"), "{t}");
    }
}

