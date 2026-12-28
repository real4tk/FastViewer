// Settings > About: "Your stats" (fun stats from the health log), the error report card with "Copy diagnostics",
// and the health log's own row (FastViewer2-health). A child of viewer_settings.rs, so it uses its page builder `B`.
//
// The numbers come from fvhealth::stats() on a worker thread (it writes what was recorded, then reads the log: a few
// ms); the page shows the last numbers at once and rebuilds when fresh ones arrive (WM_APP_HEALTH). "Copy
// diagnostics" also runs on a thread; the clipboard is set on the window's thread when the text arrives.
use super::*;
use fvhealth::Stats;
use fvlang::{t, tf, tn};
use std::sync::Mutex;

/// Posted to the window: wparam 0 = fresh stats, 1 = the diagnostics text is ready.
pub const WM_APP_HEALTH: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 24;

static STATS: Mutex<Option<Stats>> = Mutex::new(None);
static BUSY: AtomicBool = AtomicBool::new(false);
/// Every window that asked while the numbers were being read: each gets them (and rebuilds if About is open).
static WAITING: Mutex<Vec<isize>> = Mutex::new(Vec::new());
static DIAG: Mutex<Option<String>> = Mutex::new(None);

use std::sync::atomic::{AtomicBool, Ordering};

fn post(hwnd: isize, what: usize) {
    unsafe {
        let _ = windows::Win32::UI::WindowsAndMessaging::PostMessageW(Some(windows::Win32::Foundation::HWND(hwnd as _)), WM_APP_HEALTH, windows::Win32::Foundation::WPARAM(what), windows::Win32::Foundation::LPARAM(0));
    }
}

/// Asks for fresh stats (on a thread); the page rebuilds when they arrive.
pub fn refresh(hwnd: isize) {
    {
        let mut w = WAITING.lock().unwrap();
        if !w.contains(&hwnd) {
            w.push(hwnd);
        }
        if BUSY.swap(true, Ordering::AcqRel) {
            return;
        }
    }
    let spawned = std::thread::Builder::new().name("health stats".into()).spawn(move || {
        let s = if crate::util::arg("--stats-sample").is_some() { sample_stats() } else { fvhealth::stats() };
        *STATS.lock().unwrap() = Some(s);
        let to = {
            let mut w = WAITING.lock().unwrap();
            BUSY.store(false, Ordering::Release);
            std::mem::take(&mut *w)
        };
        for h in to {
            post(h, 0);
        }
    });
    if spawned.is_err() {
        BUSY.store(false, Ordering::Release);
    }
}

/// `--stats-sample <file>`: the About shots read a made-up log instead of this PC's (fvhealth sample).
fn sample_stats() -> Stats {
    let p = crate::util::arg("--stats-sample").unwrap_or_default();
    let log = fvhealth::store::read(std::path::Path::new(&p));
    fvhealth::report::stats(&log, fvhealth::sys::local_now().0)
}

pub fn copy_diagnostics(hwnd: isize) {
    let _ = std::thread::Builder::new().name("health diag".into()).spawn(move || {
        let text = fvhealth::diagnostics(crate::system::VERSION);
        *DIAG.lock().unwrap() = Some(text);
        post(hwnd, 1);
    });
}

/// "12 h 5 min", "45 min", "3 h" (stat.time.*).
pub fn time_text(secs: f64) -> String {
    let m = (secs / 60.0).round() as i64;
    let (h, mm) = (m / 60, m % 60);
    let (hs, ms) = (fvlang::fmt::int(h), mm.to_string());
    if h == 0 {
        tf("stat.time.m", &[("m", &ms)])
    } else if mm == 0 || h >= 100 {
        tf("stat.time.h", &[("h", &hs)])
    } else {
        tf("stat.time.hm", &[("h", &hs), ("m", &ms)])
    }
}

fn civil(d: fvhealth::date::Date) -> fvlang::fmt::Civil {
    fvlang::fmt::Civil { y: d.y as u16, m: d.m, d: d.d, h: 0, mi: 0 }
}

/// A tile: the big value and its label under it.
struct Tile {
    value: String,
    label: String,
}

fn tiles(s: &Stats, all: bool) -> Vec<Tile> {
    let mut v = Vec::new();
    let n = |x: u64| fvlang::fmt::int(x as i64);
    let tile = |value: String, label: String| Tile { value, label };
    v.push(tile(n(s.files()), tn("stat.files", s.files() as i64, &[])));
    v.push(tile(time_text(s.watched_secs), t("stat.watched").into()));
    v.push(tile(n(s.longest_streak as u64), tn("stat.longest", s.longest_streak as i64, &[])));
    if !all {
        return v;
    }
    if s.current_streak >= 2 {
        v.push(tile(n(s.current_streak as u64), tn("stat.current", s.current_streak as i64, &[])));
    }
    v.push(tile(n(s.days_used), tn("stat.days", s.days_used as i64, &[])));
    for (x, key) in [(s.photos, "stat.photos"), (s.videos, "stat.videos"), (s.songs, "stat.songs")] {
        if x > 0 {
            v.push(tile(n(x), tn(key, x as i64, &[])));
        }
    }
    if s.switches > 0 {
        v.push(tile(n(s.switches), tn("stat.switches", s.switches as i64, &[])));
        v.push(tile(fvlang::fmt::percent((s.blink_share * 100.0).floor()), t("stat.blink").into()));
    }
    if let Some((name, secs)) = &s.top_folder {
        v.push(tile(name.clone(), tf("stat.topFolder", &[("time", &time_text(*secs))])));
    }
    if let Some((name, secs)) = &s.top_clip {
        v.push(tile(name.clone(), tf("stat.topFile", &[("time", &time_text(*secs))])));
    }
    if s.clips_saved > 0 {
        v.push(tile(n(s.clips_saved), tn("stat.clips", s.clips_saved as i64, &[])));
    }
    if s.gifs > 0 {
        v.push(tile(n(s.gifs), tn("stat.gifs", s.gifs as i64, &[])));
    }
    if s.space_saved > 0 {
        v.push(tile(fvlang::fmt::size(s.space_saved), t("stat.space").into()));
    }
    if s.saved_secs >= 60.0 {
        v.push(tile(time_text(s.saved_secs), t("stat.faster").into()));
    }
    if let Some((d, k)) = s.busiest_day {
        v.push(tile(fvlang::fmt::date(civil(d)), tn("stat.busiest", k as i64, &[("n", &n(k))])));
    }
    if let Some(h) = s.favourite_hour {
        let key = if h >= 22 || h <= 4 { "stat.hourNight" } else if (5..=8).contains(&h) { "stat.hourMorning" } else { "stat.hour" };
        v.push(tile(tf("stat.hourValue", &[("h", &h.to_string())]), t(key).into()));
    }
    v
}

impl Viewer {
    /// Tests: Settings rebuilt now (as fresh stats or a language switch do), not laid out until the next frame.
    pub fn t_rebuild_settings(&mut self, c: &mut Ctx) {
        self.rebuild_settings(c.ui);
    }
    pub fn t_stats_all(&mut self, c: &mut Ctx, on: bool) {
        self.set.stats_all = on;
        self.rebuild_settings(c.ui);
    }
    /// The About page's rows after "Version" (viewer_settings.rs settings_rows).
    pub(in crate::viewer) fn about_rows(&mut self, ui: &mut Ui, b: &mut B) {
        self.screen_row(ui, b);
        self.stats_block(ui, b);
        self.error_card(ui, b);
        self.health_rows(ui, b);
    }

    /// Screen: the refresh rate and the last animation's real frames a second (1.x 1.16's About > Screen; phase 5).
    fn screen_row(&mut self, ui: &mut Ui, b: &mut B) {
        let hz = crate::util::screen_hz(self.hwnd as isize);
        let fps = f64::from_bits(crate::anim::LAST_ANIM_FPS.load(Ordering::Relaxed));
        // (a frame can't come more often than the screen refreshes: a count a few frames over is timing slack)
        let fps = if hz > 1 { fps.min(hz as f64) } else { fps };
        let hz_text = if hz > 1 { hz.to_string() } else { "?".into() };
        let desc = if fps > 0.0 { tf("about.screenFps", &[("hz", &hz_text), ("fps", &format!("{:.0}", fps))]) } else { tf("about.screenHz", &[("hz", &hz_text)]) };
        if b.on(ui, Page::About, t("about.screen"), &desc, t("about.screen.words")) {
            b.row(ui, t("about.screen"), &desc);
        }
    }

    fn stats_block(&mut self, ui: &mut Ui, b: &mut B) {
        if !b.on(ui, Page::About, t("about.stats"), "", t("about.stats.words")) {
            return;
        }
        let s = STATS.lock().unwrap().clone();
        if !BUSY.load(Ordering::Acquire) && !self.set.stats_asked {
            self.set.stats_asked = true;
            refresh(self.hwnd as isize);
        }
        // (the About shots read a made-up log: they show it as a log that is on)
        let on = fvhealth::enabled() || crate::util::arg("--stats-sample").is_some();
        let desc = match &s {
            None => t("about.stats.counting").to_string(),
            Some(s) if s.is_empty() => t(if on { "about.stats.empty" } else { "about.stats.off" }).to_string(),
            Some(s) => match s.since {
                Some(d) if on => tf("about.stats.since", &[("date", &fvlang::fmt::date(civil(d)))]),
                _ => t("about.stats.off").to_string(),
            },
        };
        let h = b.holder(ui);
        let pad = if ui.theme.select_inverse { 10.0 } else { 4.0 };
        // the heading: icon (Halo), "Your stats", the "since" line, and Show all / Show less on the right
        let head = ui.add(h, Kind::Spacer, Style::row().w(Size::Fill(1.0)).gap(16.0).align(Align::Center).pad(0.0, pad, 0.0, pad));
        if ui.theme.row_icons && !b.stacked && b.icons() {
            ui.add(head, Kind::Label { text: '\u{E9D2}'.to_string(), role: TextRole::RowIcon, wrap: false }, Style::leaf().w(Size::Px(20.0)));
        }
        let col = ui.add(head, Kind::Spacer, Style::col().w(Size::Fill(1.0)).gap(2.0));
        let l = ui.add(col, Kind::Label { text: t("about.stats").into(), role: TextRole::Body, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
        b.mark(ui, l, t("about.stats"));
        ui.add(col, Kind::Label { text: desc, role: TextRole::Secondary, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
        let Some(s) = s.filter(|s| !s.is_empty()) else { return };
        let all = self.set.stats_all;
        let more = b.button(ui, head, if all { t("about.stats.less") } else { t("about.stats.more") }, None, "", BtnLook::Standard, SetAct::StatsMore);
        ui.set_name(more, if all { t("about.stats.less") } else { t("about.stats.more") }, t("about.stats"));
        // the tiles: three to a row (two when Settings is narrow), each a big number over its words
        let per = if b.stacked { 2 } else { 3 };
        let ink = ui.theme.select_inverse;
        let list = tiles(&s, all);
        let grid = ui.add(h, Kind::Spacer, Style::col().w(Size::Fill(1.0)).gap(8.0).pad(0.0, 4.0, 0.0, pad + 6.0));
        for row in list.chunks(per) {
            let r = ui.add(grid, Kind::Spacer, Style::row().w(Size::Fill(1.0)).gap(8.0).align(Align::Stretch));
            for tl in row {
                let fill = if ink { Fill::None } else { Fill::Control };
                let cell = ui.add(r, Kind::Panel { fill, radius: ui.theme.r_item, edge: false, shadow: false }, Style::col().w(Size::Fill(1.0)).gap(2.0).pad(if ink { 0.0 } else { 14.0 }, 10.0, 12.0, 12.0));
                // (wraps: "3 h 17 min" was cut in a narrow window's tiles)
                ui.add(cell, Kind::Label { text: tl.value.clone(), role: TextRole::Stat, wrap: !crate::util::flag("--set-fit-old") }, Style::leaf().w(Size::Fill(1.0)));
                ui.add(cell, Kind::Label { text: tl.label.clone(), role: TextRole::Secondary, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
                ui.set_name(cell, &format!("{} {}", tl.value, tl.label), "");
            }
            // an unfilled last row keeps the tiles the same width
            for _ in row.len()..per {
                ui.add(r, Kind::Spacer, Style::leaf().w(Size::Fill(1.0)));
            }
        }
    }

    /// fvsystem's error report card (phase 4d builds its summary and Copy error report); Copy diagnostics beside it.
    fn error_card(&mut self, ui: &mut Ui, b: &mut B) {
        if !b.on(ui, Page::About, t("about.errors"), "", "error report bug diagnostics crash health") {
            return;
        }
        // fvsystem's summary (through fvlang::message in system.rs) and its error report; the diagnostics beside it
        let d = tf("about.errorsDesc", &[("summary", &crate::system::error_summary())]);
        let r = b.row(ui, t("about.errors"), &d);
        let btns = ui.add(r, Kind::Spacer, Style::row().gap(8.0).align(Align::Center));
        b.button(ui, btns, t("about.copyErrorReport"), None, t("about.copyTip"), BtnLook::Standard, SetAct::CopyReport);
        b.button(ui, btns, t("diag.copy"), None, t("diag.copy.tip"), BtnLook::Standard, SetAct::CopyDiagnostics);
        b.stack_if_wide(ui, btns);
    }

    fn health_rows(&mut self, ui: &mut Ui, b: &mut B) {
        if !b.on(ui, Page::About, t("health.keep"), t("health.keep.desc"), t("health.keep.words")) {
            return;
        }
        let id = b.sw_raw(ui, t("health.keep"), t("health.keep.desc"), self.s.health_log);
        b.map.push((id, SetKey::HealthLog));
    }

    /// WM_APP_HEALTH: fresh stats (rebuild the About page if it is open) or the diagnostics text (clipboard + toast).
    pub(in crate::viewer) fn health_msg(&mut self, c: &mut Ctx, what: usize) {
        if what == 1 {
            if let Some(text) = DIAG.lock().unwrap().take() {
                crate::textbox::clipboard_set(&text);
                c.ui.toast(t("diag.copied"), I_DONE);
                crate::util::log(&format!("health: diagnostics copied ({} characters)", text.chars().count()));
            }
            return;
        }
        if self.settings_page.is_some() && self.set.cur == Page::About {
            self.rebuild_settings(c.ui);
        }
    }
}
