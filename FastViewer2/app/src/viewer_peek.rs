// The small picture above the time bar (beta.7): where a click would land. It comes after the pointer has rested on
// the bar for a moment (crossing it shows nothing), follows at once from then on, and the last one stays until the
// next is ready. Nothing is opened, read or kept before the first time it is pointed at (strip.rs: its thread sits
// below every other, and lets the file go after 1.5 s). Not while the bar is held: the video itself follows then.
// `--peek-old` = before.
use super::*;
use crate::util::Rect;
use crate::strip;

/// The pointer rests this long before the first picture is asked for.
const REST: f64 = 0.14;

#[derive(Default)]
pub struct Peek {
    node: Option<Id>,
    /// When the pointer has rested long enough.
    pub due: Option<f64>,
    open: bool,
    asked: Option<i64>,
    subs_away: bool,
    /// (number, image) on screen.
    shown: (i64, u32),
}

/// Its box for a picture of this shape (width / height).
fn size(a: f32) -> (f32, f32) {
    let (w, h) = if a >= 16.0 / 9.0 { (213.0, 213.0 / a) } else if a >= 1.0 { (120.0 * a, 120.0) } else { (160.0 * a, 160.0) };
    (w.round().max(24.0), h.round().max(24.0))
}

impl Viewer {
    pub(super) fn time_peek(&mut self, c: &mut Ctx) {
        let at = self.feel.seek_hover.filter(|_| !util::flag("--peek-old") && !self.trimming() && self.ed.crop.is_none());
        let d = self.vid.player.as_ref().filter(|p| !p.audio_only()).map(|p| p.duration()).unwrap_or(0.0);
        let (Some((s, t)), Some(file), true) = (at.filter(|&(s, _)| c.ui.alive(s)), self.vid.file.clone(), d > 1.0) else {
            return self.peek_close(c);
        };
        if !self.peek.open {
            let now = anim::clock();
            let due = *self.peek.due.get_or_insert(now + REST);
            if now < due {
                return;
            }
            self.peek.due = None;
            self.peek.open = true;
        }
        let ui = &mut *c.ui;
        let Some(a) = self.shown_shape(ui) else { return };
        let (w, h) = size(a);
        let turn = self.rotations.get(&file).copied().unwrap_or(0).rem_euclid(360) as u32;
        let hp = (h * ui.scale).round() as u32;
        // pictures on a grid of 600 along the video: running along the bar meets the same ones again
        let step = (d / 600.0).max(0.25);
        let n = (t / step).round() as i64;
        match strip::cached(&file, strip::QUICK + n, hp, turn) {
            Some(id) if id != 0 => {
                self.peek.shown = (n, id);
                self.peek.asked = None;
            }
            _ if self.peek.asked != Some(n) => {
                self.peek.asked = Some(n);
                strip::request_quick(&file, n, (n as f64 * step).min((d - 0.05).max(0.0)), hp, turn, self.hwnd as isize, &c.gfx.tx);
            }
            _ => {}
        }
        if self.peek.shown.1 == 0 {
            return;
        }
        // right above the time (Ink draws its own beside the line)
        let r = ui.n(s).rect;
        let top = match self.feel.tip.as_ref().map(|t| t.0).filter(|&t| ui.alive(t)) {
            Some(t) => ui.n(t).style.abs.as_ref().map(|a| a.y).unwrap_or(r.y),
            // (above Ink's buttons, which lie over its line)
            None => self.bar_buttons_top(ui).min(r.b() - 44.0),
        };
        let y = (top - 6.0 - h).round();
        if y < 4.0 {
            return self.peek_close(c); // (no room for it in a very low window)
        }
        let x = (ui.mouse.0 - w / 2.0).clamp(8.0, (ui.w - w - 8.0).max(8.0)).round();
        let img = self.peek.shown.1;
        let node = match self.peek.node.filter(|&p| ui.alive(p)) {
            Some(p) => p,
            None => {
                let ov = ui.overlay;
                let p = ui.add(ov, Kind::Peek { img }, Style::leaf().w(Size::Px(w)).h(Size::Px(h)).abs(Align::Start, Align::Start, 0.0, y));
                ui.make_layer(p, 24.0);
                let ms = ui.theme.motion.ms(ui.theme.motion.fast * 0.6);
                let l = ui.layer(p);
                l.opacity.set(0.0);
                l.opacity.to_comp(1.0, ms, Curve::Out3);
                self.peek.node = Some(p);
                ui.layout_dirty = true;
                p
            }
        };
        if let Kind::Peek { img: i } = &mut ui.nm(node).kind {
            if *i != img {
                *i = img;
                ui.changed(node);
            }
        }
        let st = &mut ui.nm(node).style;
        let moved = st.abs.as_ref().is_some_and(|a| a.y != y);
        if moved {
            if let Some(a) = st.abs.as_mut() {
                a.y = y;
            }
            ui.layout_dirty = true;
        }
        self.peek_subs(ui, Some(Rect::new(x, y, w, h)));
        // (moved by its layer, like the time: nothing is drawn again while the pointer runs along the bar)
        if ui.layer(node).dx.peek() != x {
            ui.layer(node).dx.set(x);
        }
    }

    /// A subtitle under the picture fades away while it is there (half a line would stick out beside it).
    fn peek_subs(&mut self, ui: &mut Ui, peek: Option<Rect>) {
        let Some(n) = self.cap.node.filter(|&n| ui.alive(n)) else { return };
        let q = ui.n(n).rect;
        // (once away it stays away until the picture goes: no flicker while the pointer runs along)
        let away = peek.is_some_and(|p| self.peek.subs_away || q.y < p.b() + 4.0 && q.b() > p.y - 4.0 && q.x < p.r() + 4.0 && q.r() > p.x - 4.0);
        if away != self.peek.subs_away {
            self.peek.subs_away = away;
            let ms = ui.theme.motion.ms(ui.theme.motion.fast * 0.6);
            ui.layer(n).opacity.to_comp(if away { 0.0 } else { 1.0 }, ms, Curve::Out3);
            ui.base_dirty = true;
        }
    }

    fn peek_close(&mut self, c: &mut Ctx) {
        if !self.peek.open && self.peek.due.is_none() {
            return;
        }
        if self.peek.asked.is_some() && !self.trimming() {
            strip::cancel();
        }
        self.peek_subs(c.ui, None);
        let node = self.peek.node.take();
        self.peek = Default::default();
        if let Some(p) = node.filter(|&p| c.ui.alive(p)) {
            let ms = c.ui.theme.motion.ms(c.ui.theme.motion.fast * 0.6);
            let l = c.ui.layer(p);
            l.closing = true;
            l.opacity.to_comp(0.0, ms, Curve::Out3);
        }
    }

    /// (tests) the picture over the bar: its place on the grid, its box; "-" when there is none.
    pub fn t_peek(&self, ui: &Ui) -> String {
        let b = self.peek.node.filter(|&p| ui.alive(p)).map(|p| ui.n(p).rect.offset(ui.n(p).layer.as_ref().map(|l| l.dx.peek()).unwrap_or(0.0), 0.0));
        let (made, ms) = strip::stats();
        match b {
            Some(r) => format!("subsaway={} peek={} peekat={:.0},{:.0},{:.0},{:.0} peekmade={made} peekms={ms:.0}", self.peek.subs_away, self.peek.shown.0, r.x, r.y, r.w, r.h),
            None => format!("subsaway=false peek=- peekat=- peekmade={made} peekms={ms:.0}"),
        }
    }
}
