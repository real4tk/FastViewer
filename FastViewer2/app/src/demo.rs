// Phase 1a demo: every control of the UI layer over a photo, laid out like FastViewer's viewer (top bar, floating
// bottom bar, a side pane), plus scripted hidden tests (--test name) that log CPU, frames and timings.
use crate::anim::{self, Anim, Curve};
use crate::gfx::Stats;
use crate::textbox::TextBox;
use crate::theme::{LookId, MotionMode, Theme, windows_accent};
use crate::ui::*;
use crate::util::{self, cycles};
use crate::window::{Act, App, Ctx};
use std::sync::atomic::{AtomicBool, Ordering};

pub static PHOTO_READY: AtomicBool = AtomicBool::new(false);
pub fn photo_known() -> bool {
    PHOTO_READY.load(Ordering::Relaxed)
}

// Segoe Fluent Icons / MDL2 code points
pub const I_OPEN: char = '\u{E8E5}';
pub const I_DELETE: char = '\u{E74D}';
pub const I_COPY: char = '\u{E8C8}';
pub const I_ROTATE: char = '\u{E7AD}';
pub const I_MORE: char = '\u{E712}';
pub const I_INFO: char = '\u{E946}';
pub const I_MIN: char = '\u{E921}';
pub const I_MAX: char = '\u{E922}';
pub const I_RESTORE: char = '\u{E923}';
pub const I_CLOSE: char = '\u{E8BB}';
pub const I_PLAY: char = '\u{E768}';
pub const I_PAUSE: char = '\u{E769}';
pub const I_VOLUME: char = '\u{E767}';
pub const I_FULL: char = '\u{E740}';
pub const I_SAVE: char = '\u{E74E}';
pub const I_SETTINGS: char = '\u{E713}';
pub const I_SLIDESHOW: char = '\u{E786}';
pub const I_DONE: char = '\u{E73E}';

pub struct Demo {
    stage: Id,
    /// The see-through Settings page while open: (layer, its Done button).
    settings: Option<(Id, Id)>,
    top: Id,
    bottom: Id,
    pane: Id,
    title: Id,
    more: Id,
    info: Id,
    min: Id,
    max: Id,
    close: Id,
    play: Id,
    time: Id,
    seek: Id,
    speed: Id,
    toast_btn: Id,
    open: Id,
    delete: Id,
    dark_sw: Id,
    motion_btns: [Id; 3],
    list: Id,
    search: Id,
    look_dd: Id,
    zoom_dd: Id,
    counter: Id,
    rail: Id,
    keyboxes: [Id; 2],
    progress: Id,
    busy: Id,
    strip: Id,
    saving: Option<f64>,
    dialog: Option<Id>,
    playing: bool,
    pos: f64,
    last_tick: f64,
    speed_v: f32,
    pane_open: bool,
    bars_shown: bool,
    last_activity: f64,
    keep_on_top: bool,
    stats: std::sync::Arc<Stats>,
    test: Option<Test>,
}

struct Test {
    name: String,
    start: f64,
    step: u32,
    next: f64,
    c0: u64,
    r0: u64,
    p0: u64,
    u0: u64,
    f0: (u64, u64, u64, u64),
    t0: f64,
    resize_dir: i32,
    resize_n: u32,
    resize_t: f64,
}

fn btn(ui: &mut Ui, parent: Id, icon: char, name: &str, tip: &str) -> Id {
    let b = ui.add(parent, Kind::Button { label: String::new(), icon: Some(icon), look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf());
    ui.set_name(b, name, tip);
    b
}
fn caption_btn(ui: &mut Ui, parent: Id, icon: char, name: &str, close: bool) -> Id {
    let look = if close { BtnLook::CaptionClose } else { BtnLook::Caption };
    let b = ui.add(parent, Kind::Button { label: String::new(), icon: Some(icon), look, toggle: None, on: Anim::new(0.0) }, Style::leaf().h(Size::Fill(1.0)).w(Size::Px(46.0)));
    ui.set_name(b, name, name);
    b
}
fn label(ui: &mut Ui, parent: Id, text: &str, role: TextRole) -> Id {
    ui.add(parent, Kind::Label { text: text.into(), role, wrap: false }, Style::leaf())
}
fn text_btn(ui: &mut Ui, parent: Id, text: &str, look: BtnLook) -> Id {
    let b = ui.add(parent, Kind::Button { label: text.into(), icon: None, look, toggle: None, on: Anim::new(0.0) }, Style::leaf());
    b
}
fn switch(ui: &mut Ui, parent: Id, text: &str, on: bool) -> Id {
    ui.add(parent, Kind::Switch { on, label: text.into(), knob: Anim::new(if on { 1.0 } else { 0.0 }) }, Style::leaf().w(Size::Fill(1.0)))
}
fn slider(ui: &mut Ui, parent: Id, v: f32, min: f32, max: f32, step: f32, style: Style) -> Id {
    ui.add(parent, Kind::Slider { value: v, min, max, step, shown: Anim::new(v), drag: false, thumb: Anim::new(0.0) }, style)
}

impl Demo {
    pub fn build(ui: &mut Ui, stats: std::sync::Arc<Stats>) -> Demo {
        let root = ui.root;
        let stage = ui.add(root, Kind::Image { id: 1, w: 0.0, h: 0.0, opacity: Anim::new(1.0), zoom: Anim::new(1.0), px: Anim::new(0.0), py: Anim::new(0.0), rot: Anim::new(0.0), max_fit: f32::INFINITY }, Style::leaf().fill());
        ui.set_name(stage, "Photo", "");

        // top bar = title bar
        let top = ui.add(root, Kind::Panel { fill: Fill::Glass, radius: 0.0, edge: false, shadow: false }, Style::row().h(Size::Px(48.0)).pad(4.0, 0.0, 0.0, 0.0).gap(2.0).abs(Align::Stretch, Align::Start, 0.0, 0.0));
        ui.nm(top).drag = true;
        ui.set_name(top, "Top bar", "");
        ui.make_layer(top, 0.0);
        let open = btn(ui, top, I_OPEN, "Open", "Open a file (Ctrl+O)");
        let delete = btn(ui, top, I_DELETE, "Delete", "Delete (Delete)");
        btn(ui, top, I_COPY, "Copy", "Copy (Ctrl+C)");
        btn(ui, top, I_ROTATE, "Rotate", "Rotate (Ctrl+R)");
        let more = btn(ui, top, I_MORE, "More", "More options");
        let s1 = ui.add(top, Kind::Spacer, Style::leaf().w(Size::Fill(1.0)).h(Size::Fill(1.0)));
        ui.nm(s1).drag = true;
        let title = label(ui, top, "frame.png", TextRole::Body);
        ui.nm(title).drag = true;
        let s2 = ui.add(top, Kind::Spacer, Style::leaf().w(Size::Fill(1.0)).h(Size::Fill(1.0)));
        ui.nm(s2).drag = true;
        let info = ui.add(top, Kind::Button { label: String::new(), icon: Some(I_INFO), look: BtnLook::Subtle, toggle: Some(false), on: Anim::new(0.0) }, Style::leaf());
        ui.set_name(info, "Controls pane", "Show the controls pane (I)");
        let sp = ui.add(top, Kind::Spacer, Style::leaf().w(Size::Px(8.0)));
        let _ = sp;
        let min = caption_btn(ui, top, I_MIN, "Minimize", false);
        let max = caption_btn(ui, top, I_MAX, "Maximize", false);
        ui.nm(max).maxbtn = true;
        let close = caption_btn(ui, top, I_CLOSE, "Close", true);

        // floating bottom bar (frosted, pill)
        // Halo / Ink: a 52 px main button (halo / disc) in a taller bar; its glow needs a wider layer margin
        let (main_look, main_d, bar_h, bar_m) = match ui.theme.look {
            crate::theme::LookId::Halo => (BtnLook::Halo, 48.0, 72.0, 76.0),
            crate::theme::LookId::Ink => (BtnLook::Disc, 48.0, 64.0, 40.0),
            _ => (BtnLook::Subtle, 40.0, 56.0, 32.0),
        };
        let bottom = ui.add(
            root,
            Kind::Panel { fill: Fill::Glass, radius: bar_h / 2.0, edge: true, shadow: true },
            Style::row().h(Size::Px(bar_h)).w(Size::Fill(1.0)).max_w(760.0).pad(if main_look == BtnLook::Halo { 18.0 } else { (bar_h - main_d) / 2.0 + 2.0 }, 8.0, 14.0, 8.0).gap(4.0).abs(Align::Center, Align::End, 0.0, 24.0),
        );
        ui.set_name(bottom, "Player bar", "");
        ui.make_layer(bottom, bar_m);
        let play = ui.add(bottom, Kind::Button { label: String::new(), icon: Some(I_PLAY), look: main_look, toggle: Some(false), on: Anim::new(0.0) }, Style::leaf().w(Size::Px(main_d)).h(Size::Px(main_d)));
        ui.set_name(play, "Play", "Play (Space)");
        let time = ui.add(bottom, Kind::Label { text: "0:00 / 0:30".into(), role: TextRole::Body, wrap: false }, Style::leaf().w(Size::Px(84.0)).pad(8.0, 0.0, 0.0, 0.0));
        let seek = slider(ui, bottom, 0.0, 0.0, 30.0, 0.0, Style::leaf().w(Size::Fill(1.0)));
        ui.set_name(seek, "Time", "");
        let vol = btn(ui, bottom, I_VOLUME, "Volume", "Mute (M)");
        let _ = vol;
        let v = slider(ui, bottom, 80.0, 0.0, 100.0, 1.0, Style::leaf().w(Size::Px(96.0)));
        ui.set_name(v, "Volume", "");
        let speed = ui.add(bottom, Kind::Button { label: "1x".into(), icon: None, look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(48.0)));
        ui.set_name(speed, "Speed", "Speed");
        let toast_btn = btn(ui, bottom, I_SAVE, "Save a copy", "Show a toast (T)");
        btn(ui, bottom, I_FULL, "Full screen", "Full screen (F)");

        // side pane with the rest of the controls
        let pane = ui.add(
            root,
            Kind::Panel { fill: Fill::Flyout, radius: 8.0, edge: true, shadow: true },
            Style::col().w(Size::Px(320.0)).pad(16.0, 16.0, 8.0, 16.0).gap(12.0).abs_edges(Align::End, Align::Stretch, 12.0, 60.0, 12.0, 96.0),
        );
        ui.set_name(pane, "Controls", "");
        ui.make_layer(pane, 32.0);
        {
            let l = ui.layer(pane);
            l.opacity.set(0.0);
            l.dx.set(340.0);
        }
        label(ui, pane, "Controls", TextRole::Subtitle);
        let sc = ui.add(pane, Kind::Scroll(Scroller::new()), Style::col().h(Size::Fill(1.0)).gap(10.0).pad(0.0, 0.0, 10.0, 0.0));
        ui.set_name(sc, "Controls list", "");
        label(ui, sc, "Look", TextRole::Caption);
        let look_i = match ui.theme.look { LookId::Halo => 1, LookId::Ink => 2, _ => 0 };
        let look_dd = ui.add(sc, Kind::Dropdown { options: vec!["Neutral".into(), "Halo".into(), "Ink".into()], sel: look_i }, Style::leaf());
        ui.set_name(look_dd, "Look", "");
        label(ui, sc, "Settings rail", TextRole::Caption);
        let rail_items: Vec<String> = ["Appearance", "Buttons", "Keys", "Mouse", "Speed", "About"].iter().map(|s| s.to_string()).collect();
        let rail_icons = vec!['\u{E790}', '\u{E8B0}', '\u{E765}', '\u{E962}', '\u{E945}', I_INFO];
        let rh = ui.theme.rail_h;
        let rail = ui.add(sc, Kind::List { items: rail_items, icons: rail_icons, row: rh, rail: true, sel: Some(0), hot: None, sel_y: Anim::new(0.0), hot_y: Anim::new(0.0), scroll: Scroller::new() }, Style::leaf().w(Size::Fill(1.0)));
        ui.set_name(rail, "Settings pages", "");
        label(ui, sc, "Drop-down", TextRole::Caption);
        let zoom_dd = ui.add(sc, Kind::Dropdown { options: ["Fit", "50%", "100%", "200%", "400%"].iter().map(|s| s.to_string()).collect(), sel: 0 }, Style::leaf());
        ui.set_name(zoom_dd, "Zoom", "");
        label(ui, sc, "Time and photo counter", TextRole::Caption);
        let counter = ui.add(sc, Kind::Segmented { options: vec!["Big".into(), "Small".into(), "Hidden".into()], sel: 0, sel_x: Anim::new(0.0) }, Style::leaf());
        ui.set_name(counter, "Time and photo counter", "");
        label(ui, sc, "Keys", TextRole::Caption);
        let mut keyboxes = [0; 2];
        for (i, (what, k)) in [("Next file", "Right"), ("Previous file", "Left")].iter().enumerate() {
            let row = ui.add(sc, Kind::Spacer, Style::row().gap(8.0).w(Size::Fill(1.0)).align(Align::Center));
            ui.add(row, Kind::Label { text: (*what).into(), role: TextRole::Body, wrap: false }, Style::leaf().w(Size::Fill(1.0)));
            let kb = ui.add(row, Kind::KeyBox { keys: (*k).into(), listening: false }, Style::leaf().w(Size::Px(150.0)));
            ui.set_name(kb, what, "Click, then press a key. Esc cancels, Backspace clears.");
            keyboxes[i] = kb;
        }
        label(ui, sc, "Progress", TextRole::Caption);
        let progress = ui.add(sc, Kind::Progress { value: Some(0.35), shown: Anim::new(0.35), segments: 0 }, Style::leaf().w(Size::Fill(1.0)));
        ui.set_name(progress, "Saving", "");
        let busy = ui.add(sc, Kind::Progress { value: None, shown: Anim::new(0.0), segments: 0 }, Style::leaf().w(Size::Fill(1.0)));
        ui.set_name(busy, "Working", "");
        ui.show(busy, false);
        let strip = ui.add(sc, Kind::Progress { value: Some(6.0), shown: Anim::new(6.0), segments: 24 }, Style::leaf().w(Size::Fill(1.0)));
        ui.set_name(strip, "File 7 of 24", "");
        label(ui, sc, "Text boxes", TextRole::Caption);
        let search = ui.add(sc, Kind::TextBox(Box::new(TextBox::new("Search files"))), Style::leaf().h(Size::Px(32.0)));
        ui.set_name(search, "Search", "");
        let rename = ui.add(sc, Kind::TextBox(Box::new(TextBox::new("New name"))), Style::leaf().h(Size::Px(32.0)));
        if let Kind::TextBox(tb) = &mut ui.nm(rename).kind {
            tb.set("Holiday photo 2026 — Привет, 你好 🙂.png");
        }
        ui.set_name(rename, "Rename", "");
        label(ui, sc, "List", TextRole::Caption);
        let items: Vec<String> = (1..=40).map(|i| format!("IMG_{:04}.jpg", 1200 + i)).collect();
        let list = ui.add(sc, Kind::List { items, icons: Vec::new(), row: LIST_ROW, rail: false, sel: Some(2), hot: None, sel_y: Anim::new(2.0 * LIST_ROW), hot_y: Anim::new(0.0), scroll: Scroller::new() }, Style::leaf().h(Size::Px(216.0)));
        ui.set_name(list, "Files", "");
        label(ui, sc, "Buttons", TextRole::Caption);
        let row = ui.add(sc, Kind::Spacer, Style::row().gap(8.0).h(Size::Px(32.0)));
        text_btn(ui, row, "Cancel", BtnLook::Standard);
        text_btn(ui, row, "Save", BtnLook::Accent);
        let dis = text_btn(ui, row, "Off", BtnLook::Standard);
        ui.nm(dis).enabled = false;
        label(ui, sc, "Switches", TextRole::Caption);
        switch(ui, sc, "Repeat videos", true);
        switch(ui, sc, "Show captions", false);
        let dark_sw = switch(ui, sc, "Dark", ui.theme.dark);
        label(ui, sc, "Slider", TextRole::Caption);
        let sl = slider(ui, sc, 40.0, 0.0, 100.0, 1.0, Style::leaf().w(Size::Fill(1.0)));
        ui.set_name(sl, "Zoom", "");
        let long = ui.add(
            sc,
            Kind::Label { text: "Long text wraps inside the pane. DirectWrite lays it out once; drawing it again costs nothing until the text or its width changes.".into(), role: TextRole::Secondary, wrap: true },
            Style::leaf().w(Size::Fill(1.0)),
        );
        let _ = long;
        label(ui, sc, "Animations", TextRole::Caption);
        let mrow = ui.add(sc, Kind::Spacer, Style::row().gap(8.0).h(Size::Px(32.0)));
        let m1 = text_btn(ui, mrow, "Full", BtnLook::Accent);
        let m2 = text_btn(ui, mrow, "Reduced", BtnLook::Standard);
        let m3 = text_btn(ui, mrow, "Off", BtnLook::Standard);

        let test = util::arg("--test").map(|name| Test { name, start: anim::clock(), step: 0, next: anim::clock() + 1.0, c0: 0, r0: 0, p0: 0, u0: 0, f0: (0, 0, 0, 0), t0: 0.0, resize_dir: 1, resize_n: 0, resize_t: 0.0 });
        Demo {
            stage,
            top,
            bottom,
            pane,
            title,
            more,
            info,
            min,
            max,
            close,
            play,
            time,
            seek,
            speed,
            toast_btn,
            open,
            delete,
            settings: None,
            dark_sw,
            motion_btns: [m1, m2, m3],
            list,
            search,
            look_dd,
            zoom_dd,
            counter,
            rail,
            keyboxes,
            progress,
            busy,
            strip,
            saving: None,
            dialog: None,
            playing: false,
            pos: 0.0,
            last_tick: 0.0,
            speed_v: 1.0,
            pane_open: false,
            bars_shown: true,
            last_activity: anim::clock(),
            keep_on_top: false,
            stats,
            test,
        }
    }

    /// See-through Settings (DIRECTION.md §1.6): the picture behind a dark layer, a floating glass nav card, a big title.
    fn open_settings(&mut self, ui: &mut Ui) {
        if self.settings.is_some() {
            return;
        }
        let root = ui.root;
        let ink = ui.theme.look == LookId::Ink;
        let page = ui.add(root, Kind::Panel { fill: Fill::Backdrop, radius: 0.0, edge: false, shadow: false }, Style::row().align(Align::Start).gap(28.0).pad(14.0, 14.0, 28.0, 14.0).abs_edges(Align::Stretch, Align::Stretch, 0.0, 48.0, 0.0, 0.0));
        ui.set_name(page, "Settings", "");
        ui.make_layer(page, 0.0);
        let nav_fill = if ink { Fill::None } else { Fill::Glass };
        let nav = ui.add(page, Kind::Panel { fill: nav_fill, radius: 26.0, edge: !ink, shadow: false }, Style::col().w(Size::Px(232.0)).pad(8.0, 10.0, 8.0, 10.0));
        let items: Vec<String> = ["Appearance", "Buttons", "Keys", "Mouse", "Speed", "About"].iter().map(|s| s.to_string()).collect();
        let icons = vec!['\u{E790}', '\u{E8B0}', '\u{E765}', '\u{E962}', '\u{E945}', I_INFO];
        let rh = ui.theme.rail_h;
        let rail = ui.add(nav, Kind::List { items, icons, row: rh, rail: true, sel: Some(0), hot: None, sel_y: Anim::new(0.0), hot_y: Anim::new(0.0), scroll: Scroller::new() }, Style::leaf().w(Size::Fill(1.0)).h(Size::Px(rh * 6.0)));
        ui.set_name(rail, "Settings pages", "");
        let body = ui.add(page, Kind::Panel { fill: Fill::None, radius: 0.0, edge: false, shadow: false }, Style::col().align(Align::Start).w(Size::Fill(1.0)).max_w(640.0).gap(12.0).pad(0.0, 10.0, 0.0, 0.0));
        label(ui, body, "Appearance", TextRole::Title);
        label(ui, body, "Looks, colors and motion. The picture stays behind this page.", TextRole::Secondary);
        switch(ui, body, "Glow around the main button", true);
        switch(ui, body, "Reduce motion", false);
        let done = text_btn(ui, body, "Done", BtnLook::Accent);
        ui.set_name(done, "Done", "Close Settings");
        let mo = ui.theme.motion.clone();
        let l = ui.layer(page);
        l.opacity.set(0.0);
        l.opacity.to_comp(1.0, mo.ms(mo.normal), Curve::Out3);
        ui.set_focus(Some(done));
        self.settings = Some((page, done));
    }

    fn close_settings(&mut self, ui: &mut Ui) {
        if let Some((page, _)) = self.settings.take() {
            ui.set_focus(None);
            ui.remove(page);
        }
    }

    fn toggle_pane(&mut self, ui: &mut Ui, open: bool) {
        if self.pane_open == open {
            return;
        }
        self.pane_open = open;
        let mo = ui.theme.motion.clone();
        let l = ui.layer(self.pane);
        // same path in and out: slides from the right edge and back
        if open {
            l.opacity.to_comp(1.0, mo.ms(mo.normal), Curve::Out3);
            l.dx.to_comp(0.0, if mo.moves() { mo.slow } else { 0.0 }, Curve::Out3);
        } else {
            l.opacity.to_comp(0.0, mo.ms(mo.fast), Curve::Out3);
            l.dx.to_comp(340.0, if mo.moves() { mo.normal } else { 0.0 }, Curve::Out3);
            if ui.focus.map(|f| inside(ui, f, self.pane)).unwrap_or(false) {
                ui.set_focus(Some(self.info));
            }
        }
        if let Kind::Button { toggle, on, .. } = &mut ui.nm(self.info).kind {
            *toggle = Some(open);
            on.to(if open { 1.0 } else { 0.0 }, mo.ms(mo.fast), Curve::Out3);
        }
        ui.changed(self.info);
        ui.a11y_dirty = true;
    }

    /// Bars fade away after 2.5 s without the mouse moving, and come back with it (run by the compositor).
    fn show_bars(&mut self, ui: &mut Ui, on: bool) {
        if self.bars_shown == on {
            return;
        }
        self.bars_shown = on;
        let mo = ui.theme.motion.clone();
        for id in [self.top, self.bottom] {
            let l = ui.layer(id);
            l.opacity.to_comp(if on { 1.0 } else { 0.0 }, mo.ms(if on { mo.fast } else { mo.slow }), Curve::Out3);
        }
        if mo.moves() {
            let l = ui.layer(self.bottom);
            l.dy.to_comp(if on { 0.0 } else { 12.0 }, if on { mo.fast } else { mo.slow }, Curve::Out3);
        }
    }

    fn set_theme(&mut self, c: &mut Ctx, dark: bool) {
        let look = c.ui.theme.look;
        self.set_look(c, look, dark);
    }

    /// Swaps the token set (Halo and Ink are dark only); the rail takes the look's row height.
    fn set_look(&mut self, c: &mut Ctx, look: LookId, dark: bool) {
        let dark = dark || look != LookId::Neutral;
        let mode = c.ui.theme.motion.mode;
        c.ui.theme = crate::looks::theme(look, &crate::looks::Opts::now(dark, 2, 1.0), None);
        c.ui.theme.motion.mode = mode;
        let rh = c.ui.theme.rail_h;
        if let Kind::List { row, sel, sel_y, .. } = &mut c.ui.nm(self.rail).kind {
            *row = rh;
            sel_y.set(sel.unwrap_or(0) as f32 * rh);
        }
        c.ui.layout_dirty = true;
        for n in c.ui.nodes.iter_mut() {
            if let Some(l) = n.layer.as_mut() {
                l.dirty = true;
            }
        }
        c.ui.base_dirty = true;
        c.acts.push(Act::SetDark(dark));
    }

    fn set_motion(&mut self, ui: &mut Ui, m: MotionMode) {
        ui.theme.motion.mode = m;
        for (i, &b) in self.motion_btns.iter().enumerate() {
            let want = [MotionMode::Full, MotionMode::Reduced, MotionMode::Off][i] == m;
            if let Kind::Button { look, .. } = &mut ui.nm(b).kind {
                *look = if want { BtnLook::Accent } else { BtnLook::Standard };
            }
            ui.changed(b);
        }
    }

    fn update_time(&mut self, ui: &mut Ui) {
        let p = self.pos as u32;
        ui.set_text(self.time, &format!("{}:{:02} / 0:30", p / 60, p % 60));
        ui.set_value(self.seek, self.pos as f32, false);
    }

    // ------------------------------------------------------------ tests

    fn log_window(&self, what: &str, t: &Test, c: &Ctx, secs: f64) {
        let cyc = cycles() - t.c0;
        let rc = self.stats.render_cycles.load(Ordering::Relaxed).saturating_sub(t.r0);
        let uc = util::thread_cycles() - t.u0;
        let pc = crate::gfx::PACER_CYCLES.load(Ordering::Relaxed).saturating_sub(t.p0);
        let pct = |c: u64| c as f64 / 3.7e9 / secs * 100.0;
        let s = &self.stats;
        let pres = s.presents.load(Ordering::Relaxed) - t.f0.0;
        let base = s.base_draws.load(Ordering::Relaxed) - t.f0.1;
        let lay = s.layer_draws.load(Ordering::Relaxed) - t.f0.2;
        let draw_us = s.draw_us.load(Ordering::Relaxed) - t.f0.3;
        let _ = c;
        util::log(&format!(
            "test {} {}: cpu={:.2}% of one core (cycles {:.1} M over {:.2} s), presents={} ({:.0}/s) base_draws={} layer_draws={} (partial {} of all layer redraws since start) render_ms_per_present={:.3} | ui_thread={:.2}% render_thread={:.2}% pacer={:.2}% other={:.2}%",
            t.name,
            what,
            cyc as f64 / 3.7e9 / secs * 100.0,
            cyc as f64 / 1e6,
            secs,
            pres,
            pres as f64 / secs,
            base,
            lay,
            c.ui.partial_draws,
            if pres > 0 { draw_us as f64 / 1000.0 / pres as f64 } else { 0.0 },
            pct(uc),
            pct(rc),
            pct(pc),
            pct(cyc.saturating_sub(uc + rc + pc))
        ));
        let p: Vec<String> = s.prof.iter().map(|a| format!("{:.0}", a.load(Ordering::Relaxed) as f64 / pres.max(1) as f64)).collect();
        util::log(&format!("test {} frame parts (us per present, whole run): begin_draw={} draw={} end_draw={} commit={}", t.name, p[0], p[1], p[2], p[3]));
    }

    fn test_begin(&mut self) {
        if let Some(t) = self.test.as_mut() {
            t.c0 = cycles();
            t.r0 = self.stats.render_cycles.load(Ordering::Relaxed);
            t.p0 = crate::gfx::PACER_CYCLES.load(Ordering::Relaxed);
            t.u0 = util::thread_cycles();
            let s = &self.stats;
            t.f0 = (s.presents.load(Ordering::Relaxed), s.base_draws.load(Ordering::Relaxed), s.layer_draws.load(Ordering::Relaxed), s.draw_us.load(Ordering::Relaxed));
            t.t0 = anim::clock();
        }
    }

    /// Test steps run on timers (not on frame ticks), so idle measurements are not disturbed.
    /// Scripted visual and keyboard checks (one step per timer).
    fn script(&mut self, c: &mut Ctx, name: &str, step: u32) -> Option<f64> {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        let out = util::arg("--out").unwrap_or_else(|| ".".into());
        let shot = |c: &mut Ctx, n: &str| c.ui.shot = Some(format!("{}\\{}.png", out, n));
        let key = |c: &mut Ctx, k: VIRTUAL_KEY, shift: bool, ctrl: bool| {
            if !c.ui.key_down(k.0, shift, ctrl) {
                util::log(&format!("key {:?} not used by the UI", k.0));
            }
        };
        let fname = |c: &Ctx| c.ui.focus.map(|f| {
            let n = c.ui.n(f);
            let kind = match &n.kind { Kind::Button { label, .. } => format!("button '{label}'"), Kind::Switch { label, .. } => format!("switch '{label}'"), Kind::Slider { value, .. } => format!("slider {value}"), Kind::TextBox(tb) => format!("textbox '{}'", tb.text), Kind::List { sel, .. } => format!("list sel={sel:?}"), _ => "other".into() };
            format!("{} [{}]", n.name, kind)
        }).unwrap_or("-".into());
        let tb_state = |c: &Ctx, id: Id| if let Kind::TextBox(tb) = &c.ui.n(id).kind { format!("'{}' caret={} sel={:?}", tb.text, tb.caret, tb.sel()) } else { String::new() };
        match (name, step) {
            ("shots", 0) => shot(c, "1_rest"),
            ("shots", 1) => self.toggle_pane(c.ui, true),
            ("shots", 2) => shot(c, "2_pane"),
            ("shots", 3) => self.open_more(c.ui, false),
            ("shots", 4) => shot(c, "3_menu"),
            ("shots", 5) => {
                c.ui.close_menu();
                let r = c.ui.n(self.delete).rect;
                c.ui.mouse_move(r.cx(), r.cy());
                c.ui.toast("Saved a copy next to the original", I_DONE);
                return Some(1.0);
            }
            ("shots", 6) => shot(c, "4_tooltip_toast"),
            ("shots", 7) => {
                c.ui.mouse_leave();
                c.ui.activate(self.dark_sw);
                c.ui.activate(self.speed);
            }
            ("shots", 8) => shot(c, "5_light_menu"),
            ("shots", 9) => {
                c.ui.close_menu();
                c.ui.activate(self.dark_sw);
                let mut rc = windows::Win32::Foundation::RECT::default();
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(c.hwnd, &mut rc);
                }
                let s = c.ui.scale;
                rc.right = rc.left + (560.0 * s) as i32;
                rc.bottom = rc.top + (460.0 * s) as i32;
                c.acts.push(Act::SetPos(rc));
            }
            ("shots", 10) => shot(c, "6_narrow"),
            ("shots", 11) => {
                c.ui.set_focus(Some(self.search));
                for ch in "holiday 2026".chars() {
                    c.ui.char_in(ch);
                }
                key(c, VK_LEFT, true, true);
                c.ui.focus_visible = true;
            }
            ("shots", 12) => shot(c, "7_textbox"),
            ("shots", 13) => {
                c.ui.set_focus(None);
                c.ui.tab(false);
                c.ui.tab(false);
            }
            ("shots", 14) => shot(c, "8_focus"),
            ("keys", 0) => {
                self.toggle_pane(c.ui, true);
                let mut order = Vec::new();
                for _ in 0..30 {
                    c.ui.tab(false);
                    order.push(fname(c));
                }
                util::log(&format!("keys: tab order: {}", order.join(" -> ")));
                c.ui.tab(true);
                util::log(&format!("keys: shift+tab back to: {}", fname(c)));
            }
            ("keys", 1) => {
                let sw = self.dark_sw - 2;
                c.ui.set_focus(Some(sw));
                key(c, VK_SPACE, false, false);
                util::log(&format!("keys: space on switch -> {}", fname(c)));
                let zoom = self.dark_sw + 2;
                c.ui.set_focus(Some(zoom));
                key(c, VK_RIGHT, false, false);
                key(c, VK_RIGHT, false, false);
                key(c, VK_PRIOR, false, false);
                util::log(&format!("keys: right right pageup on slider(40) -> {}", fname(c)));
                key(c, VK_HOME, false, false);
                util::log(&format!("keys: home -> {}", fname(c)));
                c.ui.set_focus(Some(self.list));
                key(c, VK_DOWN, false, false);
                key(c, VK_DOWN, false, false);
                key(c, VK_END, false, false);
                util::log(&format!("keys: down down end on list(sel 2) -> {}", fname(c)));
                c.ui.set_focus(Some(self.search));
                for ch in "hello big world".chars() {
                    c.ui.char_in(ch);
                }
                key(c, VK_LEFT, false, true);
                key(c, VK_BACK, false, true);
                util::log(&format!("keys: textbox type, ctrl+left, ctrl+backspace -> {}", tb_state(c, self.search)));
                key(c, VK_HOME, false, false);
                key(c, VK_END, true, false);
                util::log(&format!("keys: home, shift+end -> {}", tb_state(c, self.search)));
                key(c, VK_DELETE, false, false);
                key(c, VIRTUAL_KEY(b'Z' as u16), false, true);
                util::log(&format!("keys: delete, ctrl+z -> {}", tb_state(c, self.search)));
                key(c, VIRTUAL_KEY(b'Z' as u16), true, true);
                util::log(&format!("keys: ctrl+shift+z (redo) -> {}", tb_state(c, self.search)));
                // the "..." menu from the keyboard
                c.ui.set_focus(Some(self.more));
                c.ui.focus_visible = true;
                key(c, VK_RETURN, false, false);
            }
            ("keys", 2) => {
                let open = c.ui.open_menu.is_some();
                key(c, VK_DOWN, false, false);
                key(c, VK_DOWN, false, false);
                let hot = c.ui.open_menu.and_then(|m| if let Kind::Menu { hot, items, .. } = &c.ui.n(m).kind { hot.map(|h| items[h].label.clone()) } else { None });
                util::log(&format!("keys: enter on More opens menu: {open}; down down -> hot item {hot:?}"));
                key(c, VK_ESCAPE, false, false);
                util::log(&format!("keys: esc closes menu: {}; focus back on {}", c.ui.open_menu.is_none(), fname(c)));
                let t = crate::a11y::build(c.ui, "demo");
                let mut roles: std::collections::BTreeMap<String, usize> = Default::default();
                let mut unnamed = Vec::new();
                for (_, n) in &t.nodes {
                    *roles.entry(format!("{:?}", n.role())).or_default() += 1;
                    let interactive = matches!(n.role(), accesskit::Role::Button | accesskit::Role::Slider | accesskit::Role::Switch | accesskit::Role::TextInput | accesskit::Role::ListBox);
                    if interactive && n.label().is_none() {
                        unnamed.push(format!("{:?}", n.role()));
                    }
                }
                util::log(&format!("a11y: {} nodes {:?}; interactive without a name: {:?}", t.nodes.len(), roles, unnamed));
            }
            ("partial", 0) => self.toggle_pane(c.ui, true),
            ("partial", s) if (1..=12).contains(&s) => {
                let at = |c: &Ctx, id: Id, fx: f32, fy: f32| {
                    let r = c.ui.n(id).rect;
                    let (dy, dx) = (0.0, if inside(c.ui, id, self.pane) { 0.0 } else { 0.0 });
                    (r.x + r.w * fx + dx, r.y + r.h * fy + dy)
                };
                match s {
                    1 => { let (x, y) = at(c, self.rail, 0.5, 0.55); c.ui.mouse_move(x, y); }
                    2 => { let (x, y) = at(c, self.zoom_dd, 0.5, 0.5); c.ui.mouse_move(x, y); }
                    3 => { let (x, y) = at(c, self.counter, 0.85, 0.5); c.ui.mouse_down(x, y); c.ui.mouse_up(x, y); }
                    4 => { let (x, y) = at(c, self.rail, 0.5, 0.2); c.ui.mouse_down(x, y); c.ui.mouse_up(x, y); c.ui.wheel(x, y, -2.0); }
                    5 => { let (x, y) = at(c, self.keyboxes[0], 0.5, 0.5); c.ui.mouse_move(x, y); }
                    6 => { let (x, y) = at(c, self.open, 0.5, 0.5); c.ui.mouse_move(x, y); }
                    7 => { let (x, y) = at(c, self.seek, 0.3, 0.5); c.ui.mouse_down(x, y); c.ui.mouse_move(x + 60.0, y); c.ui.mouse_up(x + 60.0, y); }
                    8 => c.ui.toast("Partial redraw check", I_DONE),
                    9 => { let (x, y) = at(c, self.rail, 0.5, 0.5); c.ui.wheel(x, y, 2.0); }
                    10 => c.ui.set_progress(self.progress, Some(0.8)),
                    11 => { let (x, y) = at(c, self.counter, 0.15, 0.5); c.ui.mouse_down(x, y); c.ui.mouse_up(x, y); }
                    _ => { c.ui.mouse_leave(); return Some(1.2); }
                }
                return Some(0.06);
            }
            ("partial", 13) => c.ui.shot = Some("verify".into()),
            ("controls", 0) => {
                self.toggle_pane(c.ui, true);
                c.ui.show(self.busy, true);
            }
            ("controls", 1) => shot(c, &format!("c1_pane_{}", c.ui.theme.look.name())),
            ("controls", 2) => {
                c.ui.focus_visible = true;
                c.ui.set_focus(Some(self.zoom_dd));
                key(c, VK_SPACE, false, false);
            }
            ("controls", 3) => shot(c, &format!("c2_dropdown_{}", c.ui.theme.look.name())),
            ("controls", 4) => {
                let open = c.ui.open_menu.is_some();
                key(c, VK_DOWN, false, false);
                key(c, VK_DOWN, false, false);
                key(c, VK_RETURN, false, false);
                let zs = if let Kind::Dropdown { sel, .. } = c.ui.n(self.zoom_dd).kind { sel } else { 99 };
                c.ui.set_focus(Some(self.counter));
                key(c, VK_RIGHT, false, false);
                let cs = if let Kind::Segmented { sel, .. } = c.ui.n(self.counter).kind { sel } else { 99 };
                c.ui.set_focus(Some(self.rail));
                key(c, VK_DOWN, false, false);
                key(c, VK_DOWN, false, false);
                let rs = if let Kind::List { sel, .. } = c.ui.n(self.rail).kind { sel } else { None };
                c.ui.set_focus(Some(self.keyboxes[0]));
                key(c, VK_RETURN, false, false);
                key(c, VK_CONTROL, false, true);
                key(c, VIRTUAL_KEY(b'K' as u16), false, true);
                c.ui.set_focus(Some(self.keyboxes[1]));
                key(c, VK_SPACE, false, false);
                let alt = c.ui.key_sys(b'X' as u16, false, false);
                let k: Vec<String> = self.keyboxes.iter().map(|&b| if let Kind::KeyBox { keys, listening } = &c.ui.n(b).kind { format!("{keys}{}", if *listening { " (listening)" } else { "" }) } else { String::new() }).collect();
                c.ui.set_focus(Some(self.keyboxes[0]));
                key(c, VK_RETURN, false, false);
                key(c, VK_ESCAPE, false, false);
                let kept = if let Kind::KeyBox { keys, listening } = &c.ui.n(self.keyboxes[0]).kind { format!("{keys} listening={listening}") } else { String::new() };
                c.ui.set_focus(Some(self.keyboxes[1]));
                key(c, VK_RETURN, false, false);
                util::log(&format!(
                    "controls: dropdown opened by Space: {open}; down down enter -> zoom option {zs} (want 2); segmented right -> {cs} (want 1); rail down down -> {rs:?} (want Some(2)); key boxes {k:?} (want Ctrl+K, Alt+X; alt used: {alt}); Esc keeps: {kept}"
                ));
            }
            ("controls", 5) => shot(c, &format!("c3_keys_{}", c.ui.theme.look.name())),
            ("controls", 6) => {
                key(c, VK_ESCAPE, false, false);
                let r = c.ui.n(self.stage).rect;
                c.ui.context(Some((r.x + 160.0, r.y + 260.0)));
            }
            ("controls", 7) => {
                util::log(&format!("controls: right-click menu open: {}", c.ui.open_menu.is_some()));
                shot(c, &format!("c4_context_{}", c.ui.theme.look.name()));
            }
            ("controls", 8) => {
                c.ui.close_menu();
                c.ui.set_focus(Some(self.delete));
                key(c, VK_RETURN, false, false);
            }
            ("controls", 9) => {
                let r = c.ui.n(self.open).rect;
                let h = c.ui.hit(r.cx(), r.cy());
                let dim = c.ui.modal.as_ref().map(|m| m.dim);
                util::log(&format!("controls: dialog open: {}; focus on {}; Open button blocked by the dim layer: {}", self.dialog.is_some(), fname(c), h.is_some() && h == dim));
                shot(c, &format!("c5_dialog_{}", c.ui.theme.look.name()));
            }
            ("controls", 10) => {
                let mut order = Vec::new();
                for _ in 0..3 {
                    c.ui.tab(false);
                    order.push(fname(c));
                }
                key(c, VK_ESCAPE, false, false);
                util::log(&format!("controls: tab inside dialog: {}; Esc closes: {}; focus back on {}", order.join(" -> "), c.ui.modal.is_none(), fname(c)));
                let t = crate::a11y::build(c.ui, "demo");
                let roles: Vec<String> = t.nodes.iter().map(|(_, n)| format!("{:?}", n.role())).filter(|r| ["ComboBox", "RadioGroup", "TabList", "ProgressIndicator"].contains(&r.as_str())).collect();
                util::log(&format!("controls: a11y roles of new controls: {roles:?}"));
            }
            ("controls", 11) => {
                // switches (compositor track + knob): one turned on, scrolled into view, hovered
                c.ui.activate(self.dark_sw - 2);
                c.ui.ensure_visible(self.dark_sw);
            }
            ("controls", 12) => {
                let r = c.ui.n(self.dark_sw - 2).rect;
                c.ui.mouse_move(r.x + 10.0, r.cy());
            }
            ("controls", 13) => shot(c, &format!("c6_switches_{}", c.ui.theme.look.name())),
            ("controls", 14) => {
                c.ui.set_hot_none();
                self.open_settings(c.ui);
            }
            ("controls", 15) => shot(c, &format!("c7_settings_{}", c.ui.theme.look.name())),
            ("controls", 16) => {
                let done = self.settings.map(|s| s.1).unwrap();
                c.ui.activate(done);
            }
            ("controls", 17) => util::log(&format!("controls: see-through Settings closed with Done: {}", self.settings.is_none())),
            (_, s) if s >= 15 || (name == "keys" && s >= 3) || (name == "controls" && s >= 18) || (name == "partial" && s >= 14) => {
                util::log(&format!("test {name} end: text_layouts_made={}", c.ui.text.made));
                c.acts.push(Act::Close);
                self.test = None;
                return None;
            }
            _ => {}
        }
        Some(0.7)
    }

    fn test_timer(&mut self, c: &mut Ctx) {
        let Some(t) = self.test.as_ref() else { return };
        let now = anim::clock();
        if now < t.next - 0.002 {
            return;
        }
        if t.name == "shots" || t.name == "keys" || t.name == "controls" || t.name == "partial" {
            let (name, step) = (t.name.clone(), t.step);
            if let Some(wait) = self.script(c, &name, step) {
                let t = self.test.as_mut().unwrap();
                t.step += 1;
                t.next = now + wait;
            }
            return;
        }
        let name = t.name.clone();
        let step = t.step;
        let el = now - t.start;
        let measure_from = 1.5;
        let measure_len = 3.0;
        if step == 0 && el >= measure_from {
            self.test_begin();
            if name == "play" {
                c.ui.activate(self.play);
            }
            if name == "resize" {
                c.ui.base_dirty = true; // starts the frame ticks that drive the resizing
            }
        }
        // the action of each test, repeated during the measurement
        let period = match name.as_str() {
            "fade" => 0.6,
            "pane" => 0.6,
            "menu" => 0.5,
            "spring" => 0.45,
            "hover" => 0.12,
            "toast" => 0.8,
            _ => 0.5,
        };
        if el >= measure_from && el < measure_from + measure_len {
            let k = self.test.as_ref().unwrap().step;
            match name.as_str() {
                "fade" => {
                    let on = !self.bars_shown;
                    self.show_bars(c.ui, on);
                }
                "pane" => {
                    let o = !self.pane_open;
                    self.toggle_pane(c.ui, o);
                }
                "menu" => {
                    if c.ui.open_menu.is_some() {
                        c.ui.close_menu();
                    } else {
                        self.open_more(c.ui, false);
                    }
                }
                "spring" => {
                    c.ui.activate(self.dark_sw - 2);
                    if !self.pane_open {
                        self.toggle_pane(c.ui, true);
                        c.ui.ensure_visible(self.dark_sw - 2);
                    }
                }
                "hover" => {
                    // walk the pointer across the top bar's buttons
                    let ids = [self.open, self.delete, self.more, self.info, self.min];
                    let r = c.ui.n(ids[k as usize % ids.len()]).rect;
                    c.ui.mouse_move(r.cx(), r.cy());
                }
                "toast" => c.ui.toast("Saved a copy", I_DONE),
                _ => {}
            }
            let t = self.test.as_mut().unwrap();
            t.step += 1;
            t.next = now + period;
            return;
        }
        if el >= measure_from + measure_len {
            let t = self.test.take().unwrap();
            let secs = anim::clock() - t.t0;
            self.log_window("window", &t, c, secs);
            let (n, us) = (crate::window::RESIZE_N.load(Ordering::Relaxed), crate::window::RESIZE_US.load(Ordering::Relaxed));
            if t.resize_n > 0 && n > 0 {
                util::log(&format!(
                    "test resize: {} resizes asked, {} drawn synchronously, {:.2} ms each (layout + drawing + waiting for the picture), max {:.2} ms",
                    t.resize_n,
                    n,
                    us as f64 / n as f64 / 1000.0,
                    crate::window::RESIZE_MAX_US.load(Ordering::Relaxed) as f64 / 1000.0
                ));
            }
            util::log(&format!("test {} end: frames_sent={} text_layouts_made={}", t.name, 0, c.ui.text.made));
            c.acts.push(Act::Close);
            return;
        }
        if let Some(t) = self.test.as_mut() {
            t.next = t.start + measure_from;
        }
    }

    fn ask_delete(&mut self, ui: &mut Ui) {
        let name = if let Kind::Label { text, .. } = &ui.n(self.title).kind { text.clone() } else { String::new() };
        let d = ui.dialog(&format!("Delete {name}?"), "It goes to the Recycle Bin, so you can get it back from there.", &[("Delete", BtnLook::Accent), ("Cancel", BtnLook::Standard)]);
        self.dialog = Some(d);
    }

    fn context_menu(&mut self, ui: &mut Ui, id: Id, x: f32, y: f32) {
        let kb = ui.focus_visible;
        let over_text = matches!(ui.n(id).kind, Kind::TextBox(_));
        let items = if over_text {
            vec![MenuItem::item(20, None, "Cut", "Ctrl+X"), MenuItem::item(21, None, "Copy", "Ctrl+C"), MenuItem::item(22, None, "Paste", "Ctrl+V"), MenuItem::sep(), MenuItem::item(23, None, "Select all", "Ctrl+A")]
        } else {
            vec![
                MenuItem::item(30, Some(I_OPEN), "Open with", ""),
                MenuItem::item(2, Some(I_COPY), "Copy", "Ctrl+C"),
                MenuItem::item(4, Some(I_ROTATE), "Rotate", "Ctrl+R"),
                MenuItem::item(3, Some(I_DELETE), "Delete", "Delete"),
                MenuItem::sep(),
                MenuItem::item(31, Some('\u{E838}'), "Show in folder", ""),
                MenuItem::item(32, Some('\u{E7F9}'), "Set as desktop background", ""),
                MenuItem::sep(),
                MenuItem::check(6, "Keep on top", self.keep_on_top).with_icon('\u{E718}'),
            ]
        };
        ui.open_context(id, x, y, items, kb);
    }

    fn open_more(&mut self, ui: &mut Ui, kb: bool) {
        let items = vec![
            MenuItem::heading("File"),
            MenuItem::item(1, Some(I_SAVE), "Save as", "Ctrl+S"),
            MenuItem::item(2, Some(I_COPY), "Copy", "Ctrl+C"),
            MenuItem::item(3, Some(I_DELETE), "Delete", "Delete"),
            MenuItem::sep(),
            MenuItem::heading("View"),
            MenuItem::item(4, Some(I_ROTATE), "Rotate", "Ctrl+R"),
            MenuItem::item(5, Some(I_SLIDESHOW), "Slideshow", "F5"),
            MenuItem::check(6, "Keep on top", self.keep_on_top),
            MenuItem::sep(),
            MenuItem::item(7, Some(I_SETTINGS), "Settings", "Ctrl+,"),
        ];
        ui.open_menu(self.more, items, kb);
    }
}

fn inside(ui: &Ui, id: Id, anc: Id) -> bool {
    let mut cur = Some(id);
    while let Some(c) = cur {
        if c == anc {
            return true;
        }
        cur = ui.n(c).parent;
    }
    false
}

impl App for Demo {
    fn title(&self) -> String {
        "FastViewer 2 — UI demo".into()
    }

    fn ready(&self) -> bool {
        photo_known()
    }

    fn event(&mut self, c: &mut Ctx, ev: Ev) {
        match ev {
            Ev::Click(id) if id == self.min => c.acts.push(Act::Minimize),
            Ev::Click(id) if id == self.max => c.acts.push(Act::MaxRestore),
            Ev::Click(id) if id == self.close => c.acts.push(Act::Close),
            Ev::Click(id) if id == self.more => self.open_more(c.ui, c.ui.focus_visible),
            Ev::Click(id) if id == self.speed => {
                let s = self.speed_v;
                let items = [0.5f32, 1.0, 1.5, 2.0].iter().enumerate().map(|(i, v)| MenuItem::check(100 + i as u32, &format!("{v}x"), *v == s)).collect();
                c.ui.open_menu(self.speed, items, c.ui.focus_visible);
            }
            Ev::Click(id) if id == self.toast_btn => {
                // a pretend save: the progress line fills over 2 s, the busy line runs, then a toast
                self.saving = Some(anim::now());
                c.ui.show(self.busy, true);
                c.ui.set_progress(self.progress, Some(0.0));
            }
            Ev::Click(id) if id == self.open => c.ui.toast("Not in this demo: phase 1b brings files", I_INFO),
            Ev::Click(id) if id == self.delete => self.ask_delete(c.ui),
            Ev::Dialog(d, b) if Some(d) == self.dialog => {
                self.dialog = None;
                if b == 0 {
                    c.ui.toast("Deleted (not really: this is the demo)", I_DELETE);
                }
            }
            Ev::Context(id, x, y) => self.context_menu(c.ui, id, x, y),
            Ev::Select(id, i) if id == self.look_dd => {
                let dark = c.ui.theme.dark;
                self.set_look(c, [LookId::Neutral, LookId::Halo, LookId::Ink][i.min(2)], dark);
            }
            Ev::Select(id, i) if id == self.zoom_dd => c.ui.toast(&format!("Zoom: {}", ["Fit", "50%", "100%", "200%", "400%"][i.min(4)]), I_INFO),
            Ev::Keys(id) if self.keyboxes.contains(&id) => {
                if let Kind::KeyBox { keys, .. } = &c.ui.n(id).kind {
                    let k = if keys.is_empty() { "nothing".to_string() } else { keys.clone() };
                    c.ui.toast(&format!("{}: {k}", c.ui.n(id).name), I_DONE);
                }
            }
            Ev::Click(id) if self.motion_btns.contains(&id) => {
                let i = self.motion_btns.iter().position(|&b| b == id).unwrap();
                self.set_motion(c.ui, [MotionMode::Full, MotionMode::Reduced, MotionMode::Off][i]);
            }
            Ev::Toggle(id, on) if id == self.info => {
                self.pane_open = !on;
                self.toggle_pane(c.ui, on);
            }
            Ev::Toggle(id, on) if id == self.play => {
                self.playing = on;
                self.last_tick = anim::now();
                c.ui.set_icon(self.play, if on { I_PAUSE } else { I_PLAY });
                c.ui.set_name(self.play, if on { "Pause" } else { "Play" }, if on { "Pause (Space)" } else { "Play (Space)" });
            }
            Ev::Toggle(id, on) if id == self.dark_sw => self.set_theme(c, on),
            Ev::Value(id, v) if id == self.seek => self.pos = v as f64,
            Ev::Menu(owner, item) if owner == self.speed => {
                self.speed_v = [0.5, 1.0, 1.5, 2.0][(item - 100) as usize];
                c.ui.set_text(self.speed, &format!("{}x", self.speed_v));
            }
            Ev::Menu(_, 6) => self.keep_on_top = !self.keep_on_top,
            Ev::Menu(_, 7) => self.open_settings(c.ui),
            Ev::Click(id) if self.settings.map(|s| s.1) == Some(id) => self.close_settings(c.ui),
            Ev::Menu(_, 3) => self.ask_delete(c.ui),
            Ev::Menu(_, item) => c.ui.toast(&format!("Menu item {item}"), I_INFO),
            Ev::Submit(id) if id == self.search => c.ui.toast("Search: phase 4a", I_INFO),
            _ => {}
        }
        let _ = (self.stage, self.title, self.list);
    }

    fn key(&mut self, c: &mut Ctx, vk: u16, _shift: bool, ctrl: bool) -> bool {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        self.activity(c);
        match VIRTUAL_KEY(vk) {
            VK_ESCAPE if self.pane_open => self.toggle_pane(c.ui, false),
            VK_SPACE => c.ui.activate(self.play),
            VK_DELETE if !ctrl => self.ask_delete(c.ui),
            k if k.0 == b'I' as u16 && !ctrl => {
                let o = !self.pane_open;
                self.toggle_pane(c.ui, o);
            }
            k if k.0 == b'T' as u16 && !ctrl => c.ui.toast("Saved a copy next to the original", I_DONE),
            k if k.0 == b'D' as u16 && !ctrl => {
                let d = !c.ui.theme.dark;
                c.ui.activate(self.dark_sw);
                let _ = d;
            }
            _ => return false,
        }
        true
    }

    fn activity(&mut self, c: &mut Ctx) {
        self.last_activity = anim::now();
        if self.test.is_none() {
            self.show_bars(c.ui, true);
        }
    }

    fn timers(&mut self, c: &mut Ctx) {
        let now = anim::now();
        if self.test.is_none() && self.bars_shown && now >= self.last_activity + 2.5 - 0.01 {
            let over_bar = c.ui.hot.map(|h| inside(c.ui, h, self.top) || inside(c.ui, h, self.bottom)).unwrap_or(false);
            if c.ui.open_menu.is_none() && !over_bar && c.ui.captured.is_none() {
                self.show_bars(c.ui, false);
            } else {
                self.last_activity = now;
            }
        }
        self.test_timer(c);
    }

    fn next_timer(&self) -> f64 {
        let mut t = if self.bars_shown && self.test.is_none() { self.last_activity + 2.5 } else { f64::INFINITY };
        if let Some(x) = &self.test {
            t = t.min(x.next);
        }
        t
    }

    fn image_ready(&mut self, c: &mut Ctx, id: u32, w: u32, h: u32) {
        if let Kind::Image { id: i, w: iw, h: ih, .. } = &mut c.ui.nm(self.stage).kind {
            if *i == id {
                *iw = w as f32;
                *ih = h as f32;
            }
        }
        // the glass bars show the blurred photo: redraw them
        for id in [self.top, self.bottom] {
            c.ui.touch(id);
        }
        c.ui.base_dirty = true;
        PHOTO_READY.store(true, Ordering::Relaxed);
        util::mark("photo_known");
    }

    fn tick(&mut self, c: &mut Ctx) -> bool {
        let now = anim::now();
        if self.playing {
            let dt = (now - self.last_tick).clamp(0.0, 0.1);
            self.pos = (self.pos + dt * self.speed_v as f64) % 30.0;
            self.update_time(c.ui);
        }
        if let Some(t0) = self.saving {
            let p = ((now - t0) / 2.0) as f32;
            c.ui.set_progress(self.progress, Some(p.min(1.0)));
            if p >= 1.0 {
                self.saving = None;
                c.ui.show(self.busy, false);
                c.ui.toast("Saved a copy next to the original", I_DONE);
            }
        }
        self.last_tick = now;
        if let Some(t) = self.test.as_mut() {
            if t.name == "resize" && t.c0 != 0 && t.resize_n < 1_000_000 {
                // grow and shrink the window every frame; resizing draws synchronously
                let mut rc = windows::Win32::Foundation::RECT::default();
                unsafe {
                    let _ = windows::Win32::UI::WindowsAndMessaging::GetWindowRect(c.hwnd, &mut rc);
                }
                t.resize_dir = -t.resize_dir;
                rc.right += 40 * t.resize_dir;
                rc.bottom += 24 * t.resize_dir;
                c.acts.push(Act::SetPos(rc));
                t.resize_n += 1;
                return true;
            }
        }
        self.playing || self.saving.is_some()
    }

    fn maximized_changed(&mut self, c: &mut Ctx, maxed: bool) {
        c.ui.set_icon(self.max, if maxed { I_RESTORE } else { I_MAX });
        c.ui.set_name(self.max, if maxed { "Restore" } else { "Maximize" }, if maxed { "Restore" } else { "Maximize" });
    }
}
