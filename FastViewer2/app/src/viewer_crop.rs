// Crop (phase 4b, 4 Dec 2026): 1.32.1's Crop.cs on 2.0's toolkit. Photos and videos, not music.
//
// C or "..." > Crop: the picture fits above a glass bar at the bottom; a frame over it (the rest dimmed, thirds
// inside). Drag a corner or a side to size it, inside to move it, outside for a new one. Shape: Any shape, Original,
// Square, 16:9, 9:16, 4:3, 3:4 (the frame keeps it while sized). Reset = the whole picture. The crop is of the picture
// as shown (a remembered turn is saved in). Arrows and the wheel never change the file while cropping; Space still
// plays a video; Enter saves (a copy), Esc leaves.
//
// "Save a copy": a new file next to the original (a save window there). "Save" (photo types Windows writes back:
// JPG, PNG, BMP, TIFF; videos .mp4 / .m4v / .mov): the cropped copy is made as "<name>.fvcrop.<ext>", checked, and
// takes the file's place (replace.rs: the original to the Recycle Bin under its own name, creation time kept).
use super::editor::*;
use super::*;
use crate::util::Rect;

/// How far from a side or corner a press still takes it (DIPs; 1.32.1: 12).
const GRIP: f32 = 14.0;
/// The handles: white squares this big on the corners and the middles of the sides (1.32.1: 12, side handles only
/// where the side is 56 long). `--crop-old-grips`: round 5's thin bars.
const HANDLE: f32 = 12.0;
const MIN_PX: f32 = 24.0;
/// Round 7 (the handles were tiny white specks, half outside the picture, hard to see and grab; they must be
/// fully visible and easy to grab): white brackets this long in the frame's corners and bars this long on the
/// middles of its sides, this thick, all INSIDE the frame (so on the picture, so inside the window); a corner takes a
/// press anywhere on its bracket. `--crop-r6`: round 6's squares centred on the lines, drawn under the video.
const ARM: f32 = 24.0;
const BAR: f32 = 32.0;
const THICK: f32 = 4.0;
const BAND_BOTTOM: f32 = 92.0;
const BAND_TOP: f32 = 24.0;

const M_SHAPE: u32 = 100; // + shape
const SHAPES: [(&str, f64); 7] = [("Any shape", 0.0), ("Original", -1.0), ("Square", 1.0), ("16:9", 16.0 / 9.0), ("9:16", 9.0 / 16.0), ("4:3", 4.0 / 3.0), ("3:4", 3.0 / 4.0)];

#[derive(Clone, Copy, PartialEq, Debug)]
enum Part {
    /// 0 top-left, 1 top-right, 2 bottom-right, 3 bottom-left, 4 top, 5 right, 6 bottom, 7 left.
    Grip(u8),
    Move,
    New,
}

pub struct Crop {
    pub path: PathBuf,
    pub video: bool,
    pub turn: u32,
    /// The picture as shown, in pixels (upright, turned).
    pub px: (f64, f64),
    /// The frame: x, y, width, height, each 0..1 of the picture as shown.
    pub r: [f64; 4],
    pub shape: usize,
    pub(super) bar: Id,
    size_lab: Id,
    b_shape: Id,
    b_reset: Id,
    b_cancel: Id,
    b_copy: Id,
    b_save: Id,
    dims: [Id; 4],
    frame: Id,
    grips: [Id; 8],
    /// Round 7: the frame's own layer, holding the dim, the frame and the handles, ABOVE the video (round 6 drew them
    /// on the window's base, under the video: only what stuck out past a video showed). None with `--crop-r6`.
    holder: Option<Id>,
    /// Round 7: what the bar's words were last fitted to (its width, Reset / Save shown, the shape, the hint wanted)
    /// and the level picked (CROP_LEVELS).
    fit_key: Option<(i32, bool, bool, usize, bool)>,
    level: usize,
    pub(super) hidden: Vec<Id>,
    drag: Option<(Part, (f32, f32), [f64; 4])>,
    menu: bool,
    /// Where the picture is on screen (DIPs), as last laid out.
    place: Rect,
}

fn writable(p: &Path) -> Option<&'static str> {
    let e = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
    Some(match e.as_str() {
        "jpg" | "jpeg" | "jfif" | "jpe" => "jpg",
        "png" => "png",
        "bmp" => "bmp",
        "tif" | "tiff" => "tif",
        "mp4" | "m4v" => "mp4",
        "mov" => "mov",
        _ => return None,
    })
}

impl Viewer {
    pub(super) fn crop_toggle(&mut self, c: &mut Ctx) {
        if self.ed.crop.is_some() {
            self.crop_end(c);
        } else {
            self.crop_start(c);
        }
    }

    pub(super) fn crop_start(&mut self, c: &mut Ctx) {
        if self.ed.crop.is_some() || self.grid_open() || self.settings_page.is_some() || self.editing() {
            return;
        }
        // (the new video's picture isn't shown yet: wait for it like for its player)
        if let Some(f) = self.cur.clone().filter(|f| self.shown.as_ref() != Some(f) && files::media_of(f) == Some(Media::Video)) {
            if !util::flag("--crop-key-old") {
                if self.ed.wish.as_ref().is_some_and(|(g, t, _)| g == &f && !*t) {
                    self.ed.wish = None;
                } else {
                    self.ed.wish = Some((f, false, anim::clock() + 4.0));
                }
                return;
            }
        }
        let Some(p) = self.shown.clone().filter(|s| self.cur.as_ref() == Some(s)) else { return };
        let media = files::media_of(&p);
        let video = media == Some(Media::Video);
        if video && self.player_wait(&p, false) {
            return;
        }
        if media == Some(Media::Music) || (video && self.vid.player.as_ref().map(|pl| pl.audio_only()).unwrap_or(true)) {
            c.ui.toast(fvlang::t("crop.notMedia"), I_INFO);
            return;
        }
        if self.trimming() {
            self.trim_end(c);
        }
        if self.vid.mini {
            self.act(c, A::Mini);
        }
        if !self.turn_settled(c, &p) {
            return;
        }
        let turn = self.rotations.get(&p).copied().unwrap_or(0).rem_euclid(360) as u32;
        let (w, h) = match &c.ui.n(self.stage).kind {
            Kind::Image { w, h, rot, .. } => {
                let side = (rot.target().rem_euclid(180.0) - 90.0).abs() < 1.0;
                if side { (*h as f64, *w as f64) } else { (*w as f64, *h as f64) }
            }
            _ => (0.0, 0.0),
        };
        // the picture's real size (a big photo is shown from a smaller decode)
        let full = self.slots.get(&p).map(|s| s.full).filter(|f| f.0 > 0);
        let px = match full {
            Some((fw, fh)) => {
                if turn % 180 == 90 { (fh as f64, fw as f64) } else { (fw as f64, fh as f64) }
            }
            None => (w, h),
        };
        if px.0 < 2.0 || px.1 < 2.0 {
            return;
        }
        let mut hidden = Vec::new();
        for id in self.ch.file_only.iter().copied().chain(self.ch.vbar) {
            if c.ui.alive(id) && c.ui.n(id).shown {
                c.ui.show(id, false);
                hidden.push(id);
            }
        }
        if self.info_open {
            self.toggle_info(c.ui, false);
        }
        let ids = self.crop_build(c.ui, writable(&p).is_some());
        self.slide_ends(c);
        self.ed.crop = Some(Crop {
            path: p.clone(),
            video,
            turn,
            px,
            r: [0.0, 0.0, 1.0, 1.0],
            shape: 0,
            bar: ids[0],
            size_lab: ids[1],
            b_shape: ids[2],
            b_reset: ids[3],
            b_cancel: ids[4],
            b_copy: ids[5],
            b_save: ids[6],
            dims: [ids[7], ids[8], ids[9], ids[10]],
            frame: ids[11],
            grips: [ids[12], ids[13], ids[14], ids[15], ids[16], ids[17], ids[18], ids[19]],
            holder: ids.get(20).copied(),
            fit_key: None,
            level: 0,
            hidden,
            drag: None,
            menu: false,
            place: Rect::new(0.0, 0.0, 0.0, 0.0),
        });
        self.crop_fit(c, true, true);
        self.crop_layout(c);
        util::log(&format!("crop: started on {} ({}x{} shown)", files::name(&p), px.0, px.1));
    }

    pub(super) fn crop_end(&mut self, c: &mut Ctx) {
        let Some(k) = self.ed.crop.take() else { return };
        for id in [k.bar].into_iter().chain(k.dims).chain([k.frame]).chain(k.grips).chain(k.holder) {
            if c.ui.alive(id) {
                c.ui.remove(id);
            }
        }
        // (only ids that are still the file's bars: ids are reused after a rebuild)
        let cur: Vec<Id> = self.ch.file_only.iter().copied().chain(self.ch.vbar).collect();
        for id in k.hidden {
            if c.ui.alive(id) && cur.contains(&id) {
                c.ui.show(id, true);
            }
        }
        self.sync_hidden(c.ui);
        c.ui.caption_hole = None;
        self.crop_fit(c, false, true);
        self.sync_video_ui(c.ui);
        util::log("crop: ended");
    }

    /// After the bars were rebuilt (a look change): fit the picture into the band again and lay the frame out on it.
    pub(super) fn crop_refit(&mut self, c: &mut Ctx) {
        self.crop_fit(c, true, true);
        self.crop_layout(c);
    }

    /// Round 6 (the lines must sit exactly on the picture and stay there when the window is resized or moved):
    /// a new window size fits the picture into the band again at once (round 5 kept the old zoom, and laid the frame
    /// out on the stage's size from before the resize: the layout hadn't run yet). `--crop-old-resize`: before.
    pub(super) fn crop_resized(&mut self, c: &mut Ctx) {
        if util::flag("--crop-old-resize") {
            return self.crop_layout_at(c, false);
        }
        self.crop_fit(c, true, false);
        self.crop_layout(c);
    }

    /// Every frame while cropping: the frame follows the picture while it glides (into the band, back after a
    /// resize). Nothing to do once it is where the frame is.
    pub(super) fn crop_follow(&mut self, c: &mut Ctx) {
        if util::flag("--crop-old-resize") {
            return;
        }
        let now = self.crop_place(c.ui, true);
        let at = self.ed.crop.as_ref().map(|k| k.place);
        if at.map(|a| (a.x - now.x).abs() > 0.01 || (a.y - now.y).abs() > 0.01 || (a.w - now.w).abs() > 0.01 || (a.h - now.h).abs() > 0.01).unwrap_or(false) {
            self.crop_layout(c);
        }
    }

    /// The picture fits between a band at the top and the bar at the bottom (cropping), or the whole stage again.
    fn crop_fit(&mut self, c: &mut Ctx, on: bool, glide: bool) {
        if c.ui.layout_dirty {
            c.ui.layout();
        }
        let r = c.ui.n(self.stage).rect;
        let ms = if glide && c.ui.theme.motion.moves() { c.ui.theme.motion.ms(c.ui.theme.motion.normal) } else { 0.0 };
        let top = self.crop_band_top(c.ui);
        let (z, dy) = if on {
            let (s_full, s_band) = match &c.ui.n(self.stage).kind {
                Kind::Image { w, h, rot, max_fit, .. } => {
                    let band = Rect::new(r.x + 24.0, r.y + top, (r.w - 48.0).max(10.0), (r.h - top - BAND_BOTTOM).max(10.0));
                    (crate::paint::image_scale(r, *w, *h, rot.target(), *max_fit).0, crate::paint::image_scale(band, *w, *h, rot.target(), *max_fit).0)
                }
                _ => (1.0, 1.0),
            };
            let z = if s_full > 0.0 { (s_band / s_full).min(1.0) } else { 1.0 };
            (z, (top - BAND_BOTTOM) / 2.0)
        } else {
            (1.0, 0.0)
        };
        if let Kind::Image { zoom, px, py, .. } = &mut c.ui.nm(self.stage).kind {
            zoom.to(z, ms, Curve::Out3);
            px.to(0.0, ms, Curve::Out3);
            py.to(dy, ms, Curve::Out3);
        }
        c.ui.base_dirty = true;
        self.update_zoom_label(c.ui);
    }

    /// Where the picture may begin at the top: below the buttons that stay while cropping (Open, the window's own
    /// buttons) with room for the handles and their reach, so a top corner is never under a button (round 6: the
    /// top-left corner was under Open and the top-right under Close; 1.32.1 kept 60 DIPs free). `--crop-old-grips`:
    /// round 5's 24.
    fn crop_band_top(&self, ui: &Ui) -> f32 {
        if util::flag("--crop-old-grips") {
            return BAND_TOP;
        }
        let hidden: Vec<Id> = self.ed.crop.as_ref().map(|k| k.hidden.clone()).unwrap_or_default();
        let mut clear = 0.0f32;
        for &id in &self.ch.roots {
            if !ui.alive(id) || !ui.n(id).shown || hidden.contains(&id) {
                continue;
            }
            let r = ui.n(id).rect;
            if r.y < 100.0 && r.h < 100.0 && r.w > 0.0 {
                clear = clear.max(r.b());
            }
        }
        BAND_TOP.max(clear + GRIP)
    }

    /// The picture's place on screen (DIPs, upright as shown): where it is drawn now (`now`, as paint draws it this
    /// frame) or once its glide has ended.
    fn crop_place(&self, ui: &Ui, now: bool) -> Rect {
        let r = ui.n(self.stage).rect;
        if let Kind::Image { w, h, zoom, px, py, rot, max_fit, .. } = &ui.n(self.stage).kind {
            let g = |a: &Anim| if now { a.get() } else { a.target() };
            let (s, ang) = crate::paint::image_scale(r, *w, *h, rot.target(), *max_fit);
            let s = s * g(zoom);
            let (mut dw, mut dh) = (w * s, h * s);
            if (ang.rem_euclid(180.0) - 90.0).abs() < 1.0 {
                std::mem::swap(&mut dw, &mut dh);
            }
            let (cx, cy) = (r.cx() + g(px), r.cy() + g(py));
            return Rect::new(cx - dw / 2.0, cy - dh / 2.0, dw, dh);
        }
        r
    }

    /// The cursor over the crop frame (window.rs `cursor_at`): the sides and corners show which way they size, the
    /// inside the move cross, the rest of the picture a crosshair (a new frame); 0 over a control or a menu.
    pub(super) fn crop_cursor(&self, ui: &Ui, x: f32, y: f32) -> u8 {
        let Some(k) = self.ed.crop.as_ref() else { return 0 };
        if util::flag("--crop-old-grips") || ui.open_menu.is_some() || ui.modal.is_some() || self.dialog.is_some() {
            return 0;
        }
        let part = match k.drag {
            Some((p, ..)) => Some(p),
            None => {
                if ui.hit(x, y).map(|h| !ui.n(h).drag).unwrap_or(false) {
                    return 0;
                }
                self.crop_zone(x, y)
            }
        };
        match part {
            Some(Part::Grip(0 | 2)) => 3,
            Some(Part::Grip(1 | 3)) => 4,
            Some(Part::Grip(5 | 7)) => 5,
            Some(Part::Grip(_)) => 6,
            Some(Part::Move) => 2,
            Some(Part::New) => 7,
            None => 0,
        }
    }

    /// What a press at (x, y) takes: a corner, a side, the frame (move), the picture outside it (a new frame).
    /// Round 6: the nearest side wins (1.32.1), so a small frame's right side is as easy to take as its left.
    fn crop_zone(&self, x: f32, y: f32) -> Option<Part> {
        let k = self.ed.crop.as_ref()?;
        let p = k.place;
        if p.w < 2.0 {
            return None;
        }
        let f = Rect::new(p.x + (k.r[0] as f32) * p.w, p.y + (k.r[1] as f32) * p.h, (k.r[2] as f32) * p.w, (k.r[3] as f32) * p.h);
        let old = util::flag("--crop-old-grips");
        let (dl, dr, dt, db) = ((x - f.x).abs(), (x - f.r()).abs(), (y - f.y).abs(), (y - f.b()).abs());
        let (l, r, t, b) = if old {
            (dl <= GRIP, dr <= GRIP, dt <= GRIP, db <= GRIP)
        } else {
            (dl <= GRIP && dl <= dr, dr <= GRIP && dr < dl, dt <= GRIP && dt <= db, db <= GRIP && db < dt)
        };
        let in_x = x >= f.x - GRIP && x <= f.r() + GRIP;
        let in_y = y >= f.y - GRIP && y <= f.b() + GRIP;
        // round 7: a corner takes a press anywhere on its bracket (from GRIP outside the lines to the bracket's end
        // inside), the nearest corner on a small frame
        if !old && !util::flag("--crop-r6") {
            let a = crop_arm(f).max(GRIP);
            let corners = [(f.x, f.y, 1.0f32, 1.0f32), (f.r(), f.y, -1.0, 1.0), (f.r(), f.b(), -1.0, -1.0), (f.x, f.b(), 1.0, -1.0)];
            let mut best: Option<(u8, f32)> = None;
            for (i, &(cx, cy, sx, sy)) in corners.iter().enumerate() {
                // along each side: from GRIP outside to `a` inside
                let (ix, iy) = ((x - cx) * sx, (y - cy) * sy);
                if ix >= -GRIP && ix <= a && iy >= -GRIP && iy <= a {
                    let d = ix.abs().max(iy.abs());
                    if best.map(|b| d < b.1).unwrap_or(true) {
                        best = Some((i as u8, d));
                    }
                }
            }
            if let Some((i, _)) = best {
                return Some(Part::Grip(i));
            }
        }
        Some(if l && t && in_x && in_y {
            Part::Grip(0)
        } else if r && t && in_x && in_y {
            Part::Grip(1)
        } else if r && b && in_x && in_y {
            Part::Grip(2)
        } else if l && b && in_x && in_y {
            Part::Grip(3)
        } else if t && in_x {
            Part::Grip(4)
        } else if r && in_y {
            Part::Grip(5)
        } else if b && in_x {
            Part::Grip(6)
        } else if l && in_y {
            Part::Grip(7)
        } else if f.contains(x, y) {
            Part::Move
        } else if p.inset(-GRIP).contains(x, y) {
            Part::New
        } else {
            return None;
        })
    }

    fn crop_build(&mut self, ui: &mut Ui, can_save: bool) -> Vec<Id> {
        let mut out = Vec::new();
        // the frame's parts first (under the bar; they take no pointer). Round 7: in a layer of their own over the
        // whole window, above the video (the window's base, where round 6 drew them, is under the video).
        let r6 = util::flag("--crop-r6") || util::flag("--crop-old-grips");
        let holder = if r6 {
            None
        } else {
            let h = ui.add(ui.root, Kind::Panel { fill: Fill::None, radius: 0.0, edge: false, shadow: false }, Style::col().abs(Align::Stretch, Align::Stretch, 0.0, 0.0));
            ui.set_name(h, fvlang::t("crop.frameName"), "");
            ui.make_layer(h, 2.0);
            Some(h)
        };
        let at = holder.unwrap_or(ui.root);
        let part = |ui: &mut Ui, f: Fill| ui.add(at, Kind::Panel { fill: f, radius: 0.0, edge: false, shadow: false }, Style::leaf().w(Size::Px(1.0)).h(Size::Px(1.0)).abs(Align::Start, Align::Start, 0.0, 0.0));
        let mut parts = Vec::new();
        for _ in 0..4 {
            parts.push(part(ui, Fill::Crop(0)));
        }
        parts.push(part(ui, Fill::Crop(1)));
        for i in 0..8u8 {
            parts.push(part(ui, if i < 4 && !r6 { Fill::Crop(3 + i) } else { Fill::Crop(2) }));
        }
        let w = (ui.w - 32.0).min(760.0).max(280.0);
        let rf = ui.theme.r_float.min(24.0);
        let bar = ui.add(ui.root, Kind::Panel { fill: Fill::GlassBar(false), radius: rf, edge: true, shadow: true }, Style::row().w(Size::Px(w)).h(Size::Px(52.0)).pad(14.0, 0.0, 10.0, 0.0).gap(4.0).align(Align::Center).abs(Align::Center, Align::End, 0.0, 16.0));
        ui.set_name(bar, fvlang::t("crop.barName"), "");
        ui.make_layer(bar, 40.0);
        let _title = ui.add(bar, Kind::Label { text: fvlang::t("crop.title").into(), role: TextRole::Strong, wrap: false }, Style::leaf());
        let size_lab = ui.add(bar, Kind::Label { text: String::new(), role: TextRole::Caption2, wrap: false }, Style::leaf().w(Size::Fill(1.0)).pad(10.0, 0.0, 6.0, 0.0));
        let btn = |ui: &mut Ui, label: &str, icon: char, look: BtnLook, tip: &str| {
            let b = ui.add(bar, Kind::Button { label: label.into(), icon: Some(icon), look, toggle: None, on: Anim::new(0.0) }, Style::leaf().h(Size::Px(32.0)));
            ui.set_name(b, label, tip);
            b
        };
        // (the Shape button shows the shape it is set to, as in 1.32.1: crop_layout)
        let b_shape = btn(ui, fvlang::tr_from(&["crop."], SHAPES[0].0), '\u{E7A8}', BtnLook::Subtle, fvlang::t("crop.shapeTip"));
        ui.set_name(b_shape, fvlang::t("crop.shape"), fvlang::t("crop.shapeTip"));
        let b_reset = btn(ui, fvlang::t("crop.reset"), '\u{E72C}', BtnLook::Subtle, fvlang::t("crop.resetTip"));
        let b_cancel = btn(ui, fvlang::t("crop.cancel"), I_CANCEL, BtnLook::Subtle, fvlang::t("crop.cancelTip"));
        let b_copy = btn(ui, fvlang::t("crop.saveCopy"), I_SAVE, if can_save { BtnLook::Standard } else { BtnLook::Accent }, fvlang::t("crop.saveCopyTip"));
        let b_save = btn(ui, fvlang::t("crop.save"), '\u{E74E}', BtnLook::Accent, fvlang::t("crop.saveTip"));
        if !can_save {
            ui.nm(b_save).enabled = false;
            ui.set_name(b_save, fvlang::t("crop.save"), fvlang::t("crop.saveOffTip"));
        }
        let mo = ui.theme.motion.clone();
        let l = ui.layer(bar);
        l.opacity.set(0.0);
        l.opacity.to_comp(1.0, mo.ms(mo.fast), Curve::Out3);
        if let Some(h) = holder {
            let l = ui.layer(h);
            l.opacity.set(0.0);
            l.opacity.to_comp(1.0, mo.ms(mo.fast), Curve::Out3);
        }
        out.extend([bar, size_lab, b_shape, b_reset, b_cancel, b_copy, b_save]);
        out.extend(parts);
        out.extend(holder);
        out
    }

    /// Puts the dim, the frame and the grips where the frame is; the size in pixels on the bar.
    pub(super) fn crop_layout(&mut self, c: &mut Ctx) {
        self.crop_layout_at(c, true)
    }

    fn crop_layout_at(&mut self, c: &mut Ctx, now: bool) {
        // (round 6: on the stage's size as it is now; a resize marks the layout dirty and lays it out only later)
        if now && c.ui.layout_dirty {
            c.ui.layout();
        }
        let place = self.crop_place(c.ui, now);
        let end = self.crop_place(c.ui, false);
        // the drag strip at the top of the window doesn't move the window over the picture and its frame's reach
        if !util::flag("--crop-old-grips") {
            c.ui.caption_hole = Some(end.inset(-(GRIP + 4.0)));
        }
        let Some(k) = self.ed.crop.as_mut() else { return };
        k.place = place;
        let ui = &mut *c.ui;
        let p = place;
        let f = Rect::new(p.x + (k.r[0] as f32) * p.w, p.y + (k.r[1] as f32) * p.h, (k.r[2] as f32) * p.w, (k.r[3] as f32) * p.h);
        let set = |ui: &mut Ui, id: Id, r: Rect| {
            let n = ui.nm(id);
            n.style.w = Size::Px(r.w.max(0.0));
            n.style.h = Size::Px(r.h.max(0.0));
            n.style.abs = Some(Abs { h: Align::Start, v: Align::Start, x: r.x, y: r.y, x2: 0.0, y2: 0.0 });
            ui.touch(id);
        };
        // the dim: above, below, left, right of the frame (over the picture only)
        set(ui, k.dims[0], Rect::new(p.x, p.y, p.w, f.y - p.y));
        set(ui, k.dims[1], Rect::new(p.x, f.b(), p.w, p.b() - f.b()));
        set(ui, k.dims[2], Rect::new(p.x, f.y, f.x - p.x, f.h));
        set(ui, k.dims[3], Rect::new(f.r(), f.y, p.r() - f.r(), f.h));
        set(ui, k.frame, f);
        let (cl, ln) = (14.0f32, 4.0f32);
        let hs = HANDLE / 2.0;
        // (1.32.1: side handles only where they don't crowd the corners)
        let (side_x, side_y) = (f.w >= 56.0, f.h >= 56.0);
        let sq = |cx: f32, cy: f32, on: bool| if on { Rect::new(cx - hs, cy - hs, HANDLE, HANDLE) } else { Rect::new(cx, cy, 0.0, 0.0) };
        let squares = [
            sq(f.x, f.y, true),
            sq(f.r(), f.y, true),
            sq(f.r(), f.b(), true),
            sq(f.x, f.b(), true),
            sq(f.cx(), f.y, side_x),
            sq(f.r(), f.cy(), side_y),
            sq(f.cx(), f.b(), side_x),
            sq(f.x, f.cy(), side_y),
        ];
        let bars = [
            Rect::new(f.x - 2.0, f.y - 2.0, cl, ln),
            Rect::new(f.r() - cl + 2.0, f.y - 2.0, cl, ln),
            Rect::new(f.r() - cl + 2.0, f.b() - ln + 2.0, cl, ln),
            Rect::new(f.x - 2.0, f.b() - ln + 2.0, cl, ln),
            Rect::new(f.cx() - 10.0, f.y - 2.0, 20.0, ln),
            Rect::new(f.r() - ln + 2.0, f.cy() - 10.0, ln, 20.0),
            Rect::new(f.cx() - 10.0, f.b() - ln + 2.0, 20.0, ln),
            Rect::new(f.x - 2.0, f.cy() - 10.0, ln, 20.0),
        ];
        // round 7: brackets in the corners and bars on the sides' middles, inside the frame; side bars only where
        // they keep clear of the brackets
        let a = crop_arm(f);
        let (bx, by) = (BAR.min(f.w - 2.0 * a - 8.0), BAR.min(f.h - 2.0 * a - 8.0));
        let side = |cx: f32, cy: f32, w: f32, h: f32, on: bool| if on { Rect::new(cx - w / 2.0, cy - h / 2.0, w, h) } else { Rect::new(cx, cy, 0.0, 0.0) };
        let inside = [
            Rect::new(f.x, f.y, a, a),
            Rect::new(f.r() - a, f.y, a, a),
            Rect::new(f.r() - a, f.b() - a, a, a),
            Rect::new(f.x, f.b() - a, a, a),
            side(f.cx(), f.y + THICK / 2.0, bx, THICK, bx >= 16.0),
            side(f.r() - THICK / 2.0, f.cy(), THICK, by, by >= 16.0),
            side(f.cx(), f.b() - THICK / 2.0, bx, THICK, bx >= 16.0),
            side(f.x + THICK / 2.0, f.cy(), THICK, by, by >= 16.0),
        ];
        let spots = if util::flag("--crop-old-grips") {
            bars
        } else if util::flag("--crop-r6") {
            squares
        } else {
            inside
        };
        // (never past the window's edges, whatever the frame and the window: shifted in, never cut)
        let (ww, wh) = (ui.w, ui.h);
        for (i, r) in spots.iter().enumerate() {
            let mut r = *r;
            if r.w > 0.0 && !util::flag("--crop-r6") && !util::flag("--crop-old-grips") {
                r.x = r.x.min(ww - r.w).max(0.0);
                r.y = r.y.min(wh - r.h).max(0.0);
            }
            set(ui, k.grips[i], r);
        }
        let (w, h) = if k.video {
            // (round 6: the size the saved video will have: whole pixels inside the frame, even numbers; 1.32.1 the same)
            let (_, _, w, h) = fvengine::video::crop_pixels(k.r, k.px.0 as u32, k.px.1 as u32, true);
            (w as f64, h as f64)
        } else {
            ((k.r[2] * k.px.0).round(), (k.r[3] * k.px.1).round())
        };
        // Round 5 (each thing shows only when it makes sense): Reset once the frame or its shape is
        // changed, Save / Save a copy once there is something to save (a smaller frame or a turn); until then the
        // bar says what to do. The shape is on its button, not again after the size. `--crop-all-buttons`: before.
        let whole = k.r[0] <= 1e-4 && k.r[1] <= 1e-4 && k.r[2] >= 1.0 - 1e-4 && k.r[3] >= 1.0 - 1e-4;
        let all = util::flag("--crop-all-buttons");
        let can = !whole || k.turn != 0 || all;
        let reset = !whole || k.shape != 0 || all;
        let hint_wanted = whole && k.turn == 0;
        let mut moved = false;
        for (id, on) in [(k.b_reset, reset), (k.b_copy, can), (k.b_save, can)] {
            if ui.n(id).shown != on {
                ui.show(id, on);
                moved = true;
            }
        }
        // Round 7: the bar as wide as the window allows (round 6 kept the width Crop opened with: in a window made
        // narrower the bar ran past its edges, "Crop" and "Save" cut off), its words fitted to it (crop_fit_words)
        let bw = (ui.w - 32.0).min(760.0).max(200.0);
        let key = (bw.round() as i32, reset, can, k.shape, hint_wanted);
        if moved || k.fit_key != Some(key) {
            k.fit_key = Some(key);
            if let Size::Px(old) = ui.n(k.bar).style.w {
                if (old - bw).abs() > 0.1 {
                    ui.nm(k.bar).style.w = Size::Px(bw);
                }
            }
            let title = ui.n(k.bar).children.first().copied();
            k.level = crop_fit_words(ui, bw, k, title, hint_wanted);
            ui.structure_changed();
            ui.layout();
        }
        let lab = if hint_wanted && k.level == 0 { fvlang::tf("crop.sizeHint", &[("w", &(w as u32).to_string()), ("h", &(h as u32).to_string())]) } else { format!("{} × {}", w as u32, h as u32) };
        ui.set_text(k.size_lab, &lab);
        // Round 6: the frame's new place is laid out for the next picture drawn. Round 5 never asked for a layout: the
        // lines stayed where they had been until something else was laid out (after Crop opened, on the whole
        // picture from before it glided into the band; while dragging, one step behind the pointer).
        // `--crop-old-grips`: as before.
        if !util::flag("--crop-old-grips") {
            ui.layout_dirty = true;
        }
        // (the frame's layer drawn again whole: its parts moved)
        if let Some(h) = k.holder.filter(|&h| ui.alive(h)) {
            ui.layer(h).dirty = true;
        }
        c.ui.base_dirty = true;
    }

    /// The frame's shape as width / height of the picture's fractions (0 = any).
    fn crop_ratio(&self) -> f64 {
        let Some(k) = self.ed.crop.as_ref() else { return 0.0 };
        let r = SHAPES[k.shape].1;
        let pic = k.px.0 / k.px.1;
        if r == 0.0 {
            0.0
        } else if r < 0.0 {
            1.0
        } else {
            r / pic
        }
    }

    fn crop_set_shape(&mut self, c: &mut Ctx, shape: usize) {
        let Some(k) = self.ed.crop.as_mut() else { return };
        k.shape = shape;
        let q = self.crop_ratio();
        let k = self.ed.crop.as_mut().unwrap();
        if q > 0.0 {
            // Round 8, as 1.32.1 (SetCropShape): the frame takes the shape around its middle, as big as fits IN it
            // (the whole picture: the biggest of that shape, centred). Round 5-7 grew it past the frame instead.
            let (cx, cy) = (k.r[0] + k.r[2] / 2.0, k.r[1] + k.r[3] / 2.0);
            let w = k.r[2].min(k.r[3] * q);
            let h = w / q;
            let x = (cx - w / 2.0).clamp(0.0, (1.0 - w).max(0.0));
            let y = (cy - h / 2.0).clamp(0.0, (1.0 - h).max(0.0));
            k.r = [x, y, w, h];
        }
        self.crop_layout(c);
    }

    // ------------------------------------------------------------------ mouse

    pub(super) fn crop_press(&mut self, c: &mut Ctx, x: f32, y: f32) -> bool {
        let Some(k) = self.ed.crop.as_ref() else { return false };
        let p = k.place;
        if p.w < 2.0 {
            return true;
        }
        let Some(part) = self.crop_zone(x, y) else { return true };
        let k = self.ed.crop.as_mut().unwrap();
        let start = if part == Part::New {
            let fx = (((x - p.x) / p.w) as f64).clamp(0.0, 1.0);
            let fy = (((y - p.y) / p.h) as f64).clamp(0.0, 1.0);
            [fx, fy, 0.0, 0.0]
        } else {
            k.r
        };
        k.drag = Some((part, (x, y), start));
        true
    }

    pub(super) fn crop_drag(&mut self, c: &mut Ctx, x: f32, y: f32) {
        let q = self.crop_ratio();
        let Some(k) = self.ed.crop.as_mut() else { return };
        let Some((part, (x0, y0), s)) = k.drag else { return };
        let p = k.place;
        let (dx, dy) = (((x - x0) / p.w) as f64, ((y - y0) / p.h) as f64);
        // (never more than the whole picture: a picture shown under 24 DIPs high or wide made the bounds below cross,
        // and clamp() with low > high stops the program: audit item 1)
        let (mw, mh) = (((MIN_PX / p.w) as f64).min(1.0), ((MIN_PX / p.h) as f64).min(1.0));
        let (mut l, mut t, mut r, mut b) = (s[0], s[1], s[0] + s[2], s[1] + s[3]);
        match part {
            Part::Move => {
                let nx = (s[0] + dx).clamp(0.0, (1.0 - s[2]).max(0.0));
                let ny = (s[1] + dy).clamp(0.0, (1.0 - s[3]).max(0.0));
                k.r = [nx, ny, s[2], s[3]];
                return self.crop_layout(c);
            }
            Part::New => {
                // a press outside the frame with a wobble of a few pixels is a click, not a new frame (audit C-B5)
                if (x - x0).abs() < 4.0 && (y - y0).abs() < 4.0 {
                    return;
                }
                // from the press to the pointer, either way
                let (fx, fy) = ((((x - p.x) / p.w) as f64).clamp(0.0, 1.0), (((y - p.y) / p.h) as f64).clamp(0.0, 1.0));
                let (mut w, mut h) = ((fx - s[0]).abs().max(mw), (fy - s[1]).abs().max(mh));
                if q > 0.0 {
                    if w / h > q { h = w / q } else { w = h * q }
                }
                let old = crate::util::flag("--crop-new-old");
                // 2.0.0 (final check): a shaped frame bigger than the picture is made smaller in its shape (each
                // side was cut to 1 on its own, which lost the shape)
                let (w, h) = if q > 0.0 && !old {
                    let k = (1.0 / w).min(1.0 / h).min(1.0);
                    (w * k, h * k)
                } else {
                    (w.min(1.0), h.min(1.0))
                };
                let nx = if fx >= s[0] { s[0] } else { s[0] - w };
                let ny = if fy >= s[1] { s[1] } else { s[1] - h };
                let (w, h) = if old { fit_inside_old(nx, ny, w, h, q) } else { fit_inside(nx, ny, w, h, q) };
                // (the upper bound never under 0: `clamp` with min > max closes the app. A tall thin picture with
                // 16:9 picked and a new frame drawn near its bottom did that until 2.0.0)
                k.r = if old { [nx.clamp(0.0, 1.0 - w), ny.clamp(0.0, 1.0 - h), w, h] } else { [nx.clamp(0.0, (1.0 - w).max(0.0)), ny.clamp(0.0, (1.0 - h).max(0.0)), w, h] };
                return self.crop_layout(c);
            }
            Part::Grip(g) => {
                let (gl, gt, gr, gb) = match g {
                    0 => (true, true, false, false),
                    1 => (false, true, true, false),
                    2 => (false, false, true, true),
                    3 => (true, false, false, true),
                    4 => (false, true, false, false),
                    5 => (false, false, true, false),
                    6 => (false, false, false, true),
                    _ => (true, false, false, false),
                };
                // the picture's edge wins over the minimum size (a frame already thinner than the minimum, after
                // the window got smaller, may only grow; clamp() would stop the program when the bounds cross)
                if gl { l = (s[0] + dx).min(r - mw).max(0.0) }
                if gr { r = (r + dx).max(l + mw).min(1.0) }
                if gt { t = (s[1] + dy).min(b - mh).max(0.0) }
                if gb { b = (b + dy).max(t + mh).min(1.0) }
                if q > 0.0 {
                    // keep the shape: the side moved sets the size, the opposite corner / side's middle stays
                    let (mut w, mut h) = (r - l, b - t);
                    let by_w = if gl || gr { if gt || gb { w / h > q } else { true } } else { false };
                    if by_w { h = w / q } else { w = h * q }
                    let ax = if gl { r } else if gr { l } else { (l + r) / 2.0 };
                    let ay = if gt { b } else if gb { t } else { (t + b) / 2.0 };
                    // room from the anchor towards the moving side(s)
                    let room_w = if gl { ax } else if gr { 1.0 - ax } else { 2.0 * ax.min(1.0 - ax) };
                    let room_h = if gt { ay } else if gb { 1.0 - ay } else { 2.0 * ay.min(1.0 - ay) };
                    if w > room_w { w = room_w; h = w / q }
                    if h > room_h { h = room_h; w = h * q }
                    l = if gl { ax - w } else if gr { ax } else { ax - w / 2.0 };
                    t = if gt { ay - h } else if gb { ay } else { ay - h / 2.0 };
                    r = l + w;
                    b = t + h;
                }
                // the minimum size may widen the frame again: it then moves back inside the picture (review 12 Dec)
                let (w, h) = ((r - l).max(mw.min(1.0)), (b - t).max(mh.min(1.0)));
                k.r = [l.min(1.0 - w).max(0.0), t.min(1.0 - h).max(0.0), w, h];
            }
        }
        self.crop_layout(c);
    }

    pub(super) fn crop_release(&mut self, c: &mut Ctx) {
        if let Some(k) = self.ed.crop.as_mut() {
            if let Some((Part::New, _, _)) = k.drag {
                // a click outside the frame without a drag: nothing new
                if k.r[2] < 0.01 || k.r[3] < 0.01 {
                    k.r = [0.0, 0.0, 1.0, 1.0];
                }
            }
            k.drag = None;
        }
        self.crop_layout(c);
    }

    // ------------------------------------------------------------------ keys and buttons

    pub(super) fn crop_key(&mut self, c: &mut Ctx, vk: u16, shift: bool, ctrl: bool) -> bool {
        if self.ed.crop.is_none() {
            return false;
        }
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        let v = VIRTUAL_KEY(vk);
        if v == VK_ESCAPE || self.key_is(vk, shift, ctrl, "crop") {
            self.crop_end(c);
            return true;
        }
        if v == VK_RETURN {
            self.crop_save(c, false);
            return true;
        }
        if self.key_is(vk, shift, ctrl, "play") {
            return false;
        }
        for a in ["next", "previous", "first", "last", "shuffle", "grid", "delete", "trim", "mini", "rotate", "rotateLeft", "zoomIn", "zoomOut", "fit", "actualSize"] {
            if self.key_is(vk, shift, ctrl, a) {
                return true;
            }
        }
        false
    }

    pub(super) fn crop_event(&mut self, c: &mut Ctx, ev: &Ev) -> bool {
        let Some(k) = self.ed.crop.as_ref() else { return false };
        let (b_shape, b_reset, b_cancel, b_copy, b_save, menu) = (k.b_shape, k.b_reset, k.b_cancel, k.b_copy, k.b_save, k.menu);
        match ev {
            Ev::Click(id) if *id == b_cancel => self.crop_end(c),
            Ev::Click(id) if *id == b_reset => {
                let k = self.ed.crop.as_mut().unwrap();
                k.r = [0.0, 0.0, 1.0, 1.0];
                k.shape = 0;
                self.crop_layout(c);
            }
            Ev::Click(id) if *id == b_copy => self.crop_save(c, false),
            Ev::Click(id) if *id == b_save => self.crop_save(c, true),
            Ev::Click(id) if *id == b_shape => {
                let cur = self.ed.crop.as_ref().unwrap().shape;
                let items: Vec<MenuItem> = SHAPES.iter().enumerate().map(|(i, s)| MenuItem::check(M_SHAPE + i as u32, fvlang::tr_from(&["crop."], s.0), i == cur)).collect();
                self.ed.crop.as_mut().unwrap().menu = true;
                c.ui.open_menu(b_shape, items, false);
            }
            // Round 8 (report: the crop Shape menu did nothing): a pick comes AFTER the menu's MenuClosed (ui.rs
            // close_menu, then Ev::Menu), which had already cleared `menu`: every pick was dropped. The owner is
            // enough. `--crop-shape-old`: before.
            Ev::Menu(owner, item) if (menu || !util::flag("--crop-shape-old")) && *owner == b_shape => {
                self.ed.crop.as_mut().unwrap().menu = false;
                if *item >= M_SHAPE && *item < M_SHAPE + SHAPES.len() as u32 {
                    self.crop_set_shape(c, (*item - M_SHAPE) as usize);
                }
            }
            Ev::MenuClosed(owner) if *owner == b_shape => {
                self.ed.crop.as_mut().unwrap().menu = false;
            }
            _ => return false,
        }
        true
    }

    /// Save a copy (false) or Save over the file (true).
    pub(super) fn crop_save(&mut self, c: &mut Ctx, over: bool) {
        if self.job_busy(c) {
            return;
        }
        let Some(k) = self.ed.crop.as_ref() else { return };
        let p = k.path.clone();
        let whole = k.r[0] <= 1e-4 && k.r[1] <= 1e-4 && k.r[2] >= 1.0 - 1e-4 && k.r[3] >= 1.0 - 1e-4;
        if whole && k.turn == 0 {
            c.ui.toast(fvlang::t("crop.nothing"), I_INFO);
            return;
        }
        let crop = if whole { None } else { Some([k.r[0], k.r[1], k.r[2], k.r[3]]) };
        let (turn, video) = (k.turn, k.video);
        let dir = p.parent().map(Path::to_path_buf).unwrap_or_default();
        let own = writable(&p);
        if over {
            let Some(ext) = own else { return };
            if let Some(why) = crate::replace::cant_swap(&p, if video { "video" } else { "picture" }, fvlang::t("replace.altCopy")) {
                c.ui.dialog(fvlang::t("crop.cantOverTitle"), &why, &[("OK", BtnLook::Accent)]);
                return;
            }
            let dst = free_temp(&p, "fvcrop", ext);
            let after = After::CropSave { file: p.clone() };
            if video {
                let mut job = fvengine::VideoJob::new(&p, dst, fvengine::Goal::KeepQuality);
                job.crop = crop;
                job.turn = turn;
                job.sound = fvengine::Sound::Separate;
                if let Some(pl) = &self.vid.player {
                    pl.set_playing(false);
                }
                self.crop_end(c);
                self.job_start(c, fvengine::Job::Video(job), &fvlang::tf("crop.cropping", &[("name", &(files::name(&p)).to_string())]), after);
            } else {
                let job = fvengine::photo::PhotoJob { src: p.clone(), dst, crop, turn, on_white: ext == "jpg" };
                self.crop_end(c);
                self.job_start(c, fvengine::Job::Photo(job), &fvlang::tf("crop.cropping", &[("name", &(files::name(&p)).to_string())]), after);
            }
            return;
        }
        // a copy: photos keep their type where Windows writes it (else PNG for see-through types, JPG for the rest)
        let ext = if video {
            "mp4"
        } else {
            match own {
                Some(e) if e != "mp4" && e != "mov" => e,
                _ => {
                    let e = p.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                    if matches!(e.as_str(), "webp" | "gif" | "ico" | "avif") { "png" } else { "jpg" }
                }
            }
        };
        let name = free_name(&dir, &stem_of(&p), "cropped", ext);
        let kind = match ext {
            "mp4" => fvlang::t("dialog.mp4"),
            "png" => fvlang::t("dialog.png"),
            "bmp" => fvlang::t("dialog.bmp"),
            "tif" => fvlang::t("dialog.tiff"),
            _ => fvlang::t("dialog.jpeg"),
        };
        let Some(dst) = ask_save(self.hwnd, &dir, &name, ext, kind) else { return };
        if same_file(&dst, &p) {
            c.ui.toast(fvlang::t("crop.pickOther"), I_INFO);
            return;
        }
        if video {
            let mut job = fvengine::VideoJob::new(&p, dst, fvengine::Goal::KeepQuality);
            job.crop = crop;
            job.turn = turn;
            job.sound = self.sound_choice(&p, false);
            self.crop_end(c);
            self.job_start(c, fvengine::Job::Video(job), fvlang::t("crop.savingVideo"), After::Saved);
        } else {
            let on_white = dst.extension().map(|e| { let e = e.to_string_lossy().to_lowercase(); e == "jpg" || e == "jpeg" }).unwrap_or(false);
            let job = fvengine::photo::PhotoJob { src: p.clone(), dst, crop, turn, on_white };
            self.crop_end(c);
            self.job_start(c, fvengine::Job::Photo(job), fvlang::t("crop.savingPicture"), After::Saved);
        }
    }

    // ------------------------------------------------------------------ tests

    pub fn t_crop(&self) -> Option<([f64; 4], (f64, f64), Rect)> {
        self.ed.crop.as_ref().map(|k| (k.r, k.px, k.place))
    }
    /// The crop frame's parts as laid out: (frame, the 8 handles).
    pub fn t_crop_parts(&self, ui: &mut Ui) -> Option<(Rect, Vec<Rect>)> {
        // (as the next picture will draw them: laid out first, as `build_frame` does)
        if ui.layout_dirty && !util::flag("--crop-old-grips") {
            ui.layout();
        }
        self.ed.crop.as_ref().map(|k| (ui.n(k.frame).rect, k.grips.iter().map(|&g| ui.n(g).rect).collect()))
    }
    /// What a press at (x, y) would take: "grip0".."grip7", "move", "new" or "none"; and the cursor there.
    pub fn t_crop_zone(&self, ui: &Ui, x: f32, y: f32) -> (String, u8) {
        let z = match self.crop_zone(x, y) {
            Some(Part::Grip(g)) => format!("grip{g}"),
            Some(Part::Move) => "move".into(),
            Some(Part::New) => "new".into(),
            None => "none".into(),
        };
        (z, self.crop_cursor(ui, x, y))
    }
    pub fn t_crop_press(&mut self, c: &mut Ctx, x: f32, y: f32) -> bool {
        self.crop_press(c, x, y)
    }
    pub fn t_crop_drag(&mut self, c: &mut Ctx, x: f32, y: f32) {
        self.crop_drag(c, x, y)
    }
    pub fn t_crop_release(&mut self, c: &mut Ctx) {
        self.crop_release(c)
    }
    pub fn t_crop_set(&mut self, c: &mut Ctx, r: [f64; 4], shape: usize) {
        if let Some(k) = self.ed.crop.as_mut() {
            k.r = r;
        }
        self.crop_set_shape(c, shape);
    }
    pub fn t_crop_save(&mut self, c: &mut Ctx, over: bool) {
        self.crop_save(c, over);
    }
    /// The crop bar's buttons as shown: [label] (hidden ones left out).
    pub fn t_crop_row(&self, ui: &Ui) -> String {
        let Some(k) = self.ed.crop.as_ref() else { return "no crop bar".into() };
        [k.b_shape, k.b_reset, k.b_cancel, k.b_copy, k.b_save].iter().filter(|&&b| ui.alive(b) && ui.n(b).shown).map(|&b| match &ui.n(b).kind {
            Kind::Button { label, .. } => format!("[{label}]"),
            _ => String::new(),
        }).collect::<Vec<_>>().join(" ")
    }
    /// Clicks a crop bar button by its label.
    pub fn t_crop_click(&mut self, c: &mut Ctx, label: &str) -> bool {
        let Some(k) = self.ed.crop.as_ref() else { return false };
        let ids = [k.b_shape, k.b_reset, k.b_cancel, k.b_copy, k.b_save];
        // (by its word, or its name when a narrow bar shows only its icon)
        let Some(id) = (if label == "Shape" { Some(k.b_shape) } else { ids.into_iter().find(|&b| matches!(&c.ui.n(b).kind, Kind::Button { label: l, .. } if l == label) || c.ui.n(b).name == label) }) else { return false };
        self.crop_event(c, &Ev::Click(id))
    }
    /// The Shape button and the shape set now (round 8 tests).
    pub fn t_crop_shape(&self) -> Option<(Id, usize)> {
        self.ed.crop.as_ref().map(|k| (k.b_shape, k.shape))
    }
    /// The crop bar (round 7 tests: inside the window, nothing in it cut off).
    pub fn t_crop_bar(&self) -> Option<Id> {
        self.ed.crop.as_ref().map(|k| k.bar)
    }
    pub fn t_crop_toggle(&mut self, c: &mut Ctx) {
        self.crop_toggle(c);
    }
}

/// A frame of shape q (0 = any) at (x, y) kept inside the picture: a shaped frame gets smaller in its shape until
/// both sides fit (never wider or taller than the room from (x, y) to the picture's far edges).
fn fit_inside(x: f64, y: f64, w: f64, h: f64, q: f64) -> (f64, f64) {
    let (x, y) = (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0));
    let (aw, ah) = (1.0 - x, 1.0 - y);
    if q > 0.0 && w > 0.0 && h > 0.0 {
        let k = (aw / w).min(ah / h).min(1.0);
        ((w * k).min(aw), (h * k).min(ah))
    } else {
        (w.min(aw), h.min(ah))
    }
}

/// `--crop-new-old`: as it was until 2.0.0 (its second step could make the frame wider than the picture).
fn fit_inside_old(x: f64, y: f64, mut w: f64, mut h: f64, q: f64) -> (f64, f64) {
    let (x, y) = (x.max(0.0), y.max(0.0));
    if x + w > 1.0 {
        w = 1.0 - x;
        if q > 0.0 { h = w / q }
    }
    if y + h > 1.0 {
        h = 1.0 - y;
        if q > 0.0 { w = h * q }
    }
    (w, h)
}

/// How long the corners' brackets are on a frame (shorter on a small frame, so they never meet).
fn crop_arm(f: Rect) -> f32 {
    ARM.min(f.w * 0.3).min(f.h * 0.3).max(THICK * 2.0)
}

/// The crop bar at each width, widest first (round 7; as the trim bar's TRIM_LEVELS, the user's rule: shorten, drop
/// words only when really narrow, the saving buttons always keep theirs): (what the log says, the hint after the size,
/// the title "Crop", Reset and Cancel with their words, the shape's word on its button, the size).
const CROP_LEVELS: [(&str, bool, bool, bool, bool, bool); 6] = [
    ("every word", true, true, true, true, true),
    ("no hint", false, true, true, true, true),
    ("Reset, Cancel as icons", false, true, false, true, true),
    ("no title", false, false, false, true, true),
    ("the shape as its icon", false, false, false, false, true),
    ("no size", false, false, false, false, false),
];

/// Picks the first level (CROP_LEVELS) whose row fits the bar `w` wide and sets the words for it; the level picked.
fn crop_fit_words(ui: &mut Ui, w: f32, k: &Crop, title: Option<Id>, hint_wanted: bool) -> usize {
    let room = w - 24.0; // (the bar's padding: 14 left, 10 right)
    let set = |ui: &mut Ui, id: Id, s: &str| {
        if let Kind::Button { label, .. } = &mut ui.nm(id).kind {
            if label != s {
                *label = s.to_string();
            }
        }
        ui.touch(id);
    };
    let mut pick = CROP_LEVELS.len() - 1;
    // 2.0.0 (final check): narrower still (long words in the smallest window: in Russian "Save" ran out of the bar
    // and the window at 420 wide and less): the saving buttons keep their words and give up their icons, then the
    // three icon buttons get narrower. Both are put back first, for every wider level. (`--crop-narrow-old` = before)
    let fix = !crate::util::flag("--crop-narrow-old");
    let narrow = |ui: &mut Ui, on: bool| {
        for (id, ic) in [(k.b_copy, I_SAVE), (k.b_save, '\u{E74E}')] {
            if let Kind::Button { icon, .. } = &mut ui.nm(id).kind {
                *icon = if on { None } else { Some(ic) };
            }
            ui.touch(id);
        }
    };
    let slim = |ui: &mut Ui, on: bool| {
        for id in [k.b_shape, k.b_reset, k.b_cancel] {
            ui.nm(id).style.w = if on { Size::Px(34.0) } else { Size::Auto };
        }
    };
    if fix {
        narrow(ui, false);
        slim(ui, false);
    }
    for (i, &(_, hint, t, words, shape, size)) in CROP_LEVELS.iter().enumerate() {
        set(ui, k.b_reset, if words { fvlang::t("crop.reset") } else { "" });
        set(ui, k.b_cancel, if words { fvlang::t("crop.cancel") } else { "" });
        set(ui, k.b_shape, if shape { fvlang::tr_from(&["crop."], SHAPES[k.shape].0) } else { "" });
        if let Some(t_id) = title {
            ui.show(t_id, t);
        }
        ui.show(k.size_lab, size);
        // (the size measured at its widest, so the row doesn't change while a side is dragged)
        ui.set_text(k.size_lab, if hint && hint_wanted { fvlang::t("crop.sizeHintWidest") } else { "8888 × 8888" });
        let parts: Vec<Id> = title.into_iter().chain([k.size_lab, k.b_shape, k.b_reset, k.b_cancel, k.b_copy, k.b_save]).filter(|&id| ui.n(id).shown).collect();
        let mut need = parts.iter().map(|&id| ui.measure(id, 1e4, 34.0).0).sum::<f32>() + 4.0 * parts.len().saturating_sub(1) as f32;
        if fix && need > room && i == CROP_LEVELS.len() - 1 {
            narrow(ui, true);
            need = parts.iter().map(|&id| ui.measure(id, 1e4, 34.0).0).sum::<f32>() + 4.0 * parts.len().saturating_sub(1) as f32;
            if need > room {
                slim(ui, true);
            }
            util::log(&format!("crop: bar {w:.0} wide: the saving buttons without icons{}", if need > room { ", narrow icon buttons" } else { "" }));
        }
        if need <= room || i == CROP_LEVELS.len() - 1 {
            pick = i;
            if i > 0 || !hint_wanted {
                util::log(&format!("crop: bar {w:.0} wide: {}", CROP_LEVELS[i].0));
            }
            break;
        }
    }
    pick
}

