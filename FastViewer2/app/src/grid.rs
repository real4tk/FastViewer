// The grid of thumbnails ("All files") and the thumbnail strip (phase 4a): ONE drawn control, not a node per file.
// It holds a small record per file and lays out / paints only the tiles on screen, so a folder of thousands of
// files opens as fast as one of ten and scrolling costs the same whatever the folder's size. The pictures come
// from thumbs.rs (Windows' thumbnail cache); the viewer asks for those near the view and lets go of the rest
// (viewer_grid.rs), so memory stays at a few screens of small pictures.
use crate::anim::{self, Anim, Curve};
use crate::gfx::Cmd;
use crate::ui::{Id, Kind, Scroller, Ui};
use crate::util::{Color, Rect};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum TileKind {
    Photo,
    Video,
    Music,
}

pub struct Tile {
    pub name: String,
    pub kind: TileKind,
    /// The thumbnail's picture id (0 = none yet) and its size in pixels.
    pub thumb: u32,
    pub tw: f32,
    pub th: f32,
    /// The thumbnail asked for (its picture id; 0 = not asked); `failed` = Windows has none for this file (its
    /// kind's icon stays).
    pub req: u32,
    pub failed: bool,
    /// When the thumbnail arrived (it fades in).
    pub since: f64,
    /// A video's or song's length ("1:23"; empty = not known yet / a photo).
    pub badge: String,
    /// Index in the viewer's own list of files.
    pub file: usize,
}

/// Where the tiles are for a given size of the control.
#[derive(Clone, Copy, Debug, Default)]
pub struct Geo {
    pub cols: usize,
    pub rows: usize,
    pub x0: f32,
    pub step_x: f32,
    pub row_h: f32,
    pub content_h: f32,
}

pub struct Grid {
    pub tiles: Vec<Tile>,
    /// The picture box's side (DIPs).
    pub tile: f32,
    /// File names under the tiles.
    pub names: bool,
    /// One row with the marked tile in the middle (the thumbnail strip) instead of a scrolling grid.
    pub strip: bool,
    /// The marked tile: the file on screen, moved by the arrow keys.
    pub sel: Option<usize>,
    pub hot: Option<usize>,
    /// The tile a press began on (a click opens it when the button comes up on the same tile).
    pub pressed: Option<usize>,
    pub scroll: Scroller,
    /// The mark glides: its place in content coordinates (grid: x, y; strip: the index in the middle).
    ring_x: Anim,
    ring_y: Anim,
    ring_on: bool,
    /// Thumbnails fill their tile (cropped) instead of sitting whole inside it.
    pub cover: bool,
    /// The tile size glides when it changes (Small / Medium / Large).
    pub tile_anim: Anim,
    /// The search's words (lower case): where a name contains one, that part of the name is marked.
    pub marks: Vec<String>,
}

pub const PAD: f32 = 16.0;
pub const GAP: f32 = 10.0;
pub const NAME_H: f32 = 24.0;
const BAR: f32 = 8.0;
/// A thumbnail's fade-in (ms at Full motion).
const FADE_MS: f32 = 140.0;

pub fn clock_text(s: f64) -> String {
    let t = s.round().max(0.0) as u64;
    if t >= 3600 { format!("{}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60) } else { format!("{}:{:02}", t / 60, t % 60) }
}

impl Grid {
    pub fn new(tile: f32, names: bool, strip: bool) -> Grid {
        Grid { tiles: Vec::new(), tile, names, strip, sel: None, hot: None, pressed: None, scroll: Scroller::new(), ring_x: Anim::new(0.0), ring_y: Anim::new(0.0), ring_on: false, cover: true, tile_anim: Anim::new(tile), marks: Vec::new() }
    }

    pub fn geo(&self, r: Rect) -> Geo {
        let tile = self.tile;
        if self.strip {
            return Geo { cols: self.tiles.len().max(1), rows: 1, x0: r.x, step_x: tile + 6.0, row_h: r.h, content_h: r.h };
        }
        let avail = (r.w - 2.0 * PAD - BAR).max(tile);
        let cols = (((avail + GAP) / (tile + GAP)).floor() as usize).max(1);
        // the tiles spread over the width; a gap that would get too wide is capped and the block centred
        let mut gap = if cols > 1 { (avail - cols as f32 * tile) / (cols - 1) as f32 } else { 0.0 };
        let mut x0 = r.x + PAD;
        if gap > GAP * 2.4 || cols == 1 {
            gap = if cols > 1 { GAP * 2.4 } else { 0.0 };
            x0 = r.x + PAD + (avail - (cols as f32 * tile + (cols - 1) as f32 * gap)) / 2.0;
        }
        let row_h = tile + if self.names { NAME_H } else { 0.0 } + GAP;
        let rows = self.tiles.len().div_ceil(cols);
        let content_h = if rows == 0 { 0.0 } else { PAD + rows as f32 * row_h - GAP + PAD };
        Geo { cols, rows, x0: x0.round(), step_x: tile + gap, row_h, content_h }
    }

    /// The scroll range for this size (after the tiles or the size changed).
    pub fn sync(&mut self, r: Rect) {
        if self.strip {
            self.scroll.max = 0.0;
            return;
        }
        let g = self.geo(r);
        self.scroll.max = (g.content_h - r.h).max(0.0);
        let o = self.scroll.offset.target();
        if o > self.scroll.max {
            self.scroll.offset.set(self.scroll.max);
        }
    }

    /// Tile `i`'s picture box in window coordinates (grid: scrolled by `off`; strip: around the index `mid`).
    fn tile_rect(&self, g: &Geo, r: Rect, i: usize, off: f32) -> Rect {
        if self.strip {
            let x = r.cx() - self.tile / 2.0 + (i as f32 - off) * g.step_x;
            return Rect::new(x, r.y + (r.h - self.tile) / 2.0, self.tile, self.tile);
        }
        let (col, row) = (i % g.cols, i / g.cols);
        Rect::new(g.x0 + col as f32 * g.step_x, r.y + PAD + row as f32 * g.row_h - off, self.tile, self.tile)
    }

    /// Tile `i`'s picture box where it is now (window coordinates); an empty box for None.
    pub fn tile_box(&self, r: Rect, i: Option<usize>) -> Rect {
        let Some(i) = i else { return Rect::default() };
        let g = self.geo(r);
        let off = if self.strip { self.ring_x.peek() } else { self.scroll.offset.peek() };
        self.tile_rect(&g, r, i, off)
    }

    /// The tiles on screen (first, one past the last), with `extra` screens more each way.
    pub fn visible(&self, r: Rect, extra: f32) -> (usize, usize) {
        let n = self.tiles.len();
        if n == 0 || r.w <= 0.0 || r.h <= 0.0 {
            return (0, 0);
        }
        let g = self.geo(r);
        if self.strip {
            let mid = self.ring_x.peek();
            let half = (r.w / 2.0 / g.step_x).ceil() * (1.0 + extra) + 1.0;
            let a = (mid - half).floor().max(0.0) as usize;
            let b = ((mid + half).ceil().max(0.0) as usize + 1).min(n);
            return (a.min(n), b);
        }
        let off = self.scroll.offset.peek();
        let (top, bot) = (off - extra * r.h, off + r.h + extra * r.h);
        let r0 = ((top - PAD) / g.row_h).floor().max(0.0) as usize;
        let r1 = ((bot - PAD) / g.row_h).ceil().max(0.0) as usize;
        ((r0 * g.cols).min(n), (r1 * g.cols).min(n))
    }

    /// Which tile is under a point (window coordinates)?
    pub fn index_at(&self, r: Rect, x: f32, y: f32) -> Option<usize> {
        if !r.contains(x, y) || self.tiles.is_empty() {
            return None;
        }
        let g = self.geo(r);
        if self.strip {
            let mid = self.ring_x.peek();
            let f = (x - (r.cx() - self.tile / 2.0)) / g.step_x + mid;
            let i = f.floor();
            if i < 0.0 || i as usize >= self.tiles.len() || (f - i) * g.step_x > self.tile {
                return None;
            }
            return Some(i as usize);
        }
        if x > r.r() - BAR - 4.0 && self.scroll.max > 0.0 {
            return None; // the scroll bar
        }
        let off = self.scroll.offset.peek();
        let cy = y - r.y - PAD + off;
        let cx = x - g.x0;
        if cx < 0.0 || cy < 0.0 {
            return None;
        }
        let (col, row) = ((cx / g.step_x).floor() as usize, (cy / g.row_h).floor() as usize);
        if col >= g.cols || cx - col as f32 * g.step_x > self.tile || cy - row as f32 * g.row_h > g.row_h - GAP {
            return None;
        }
        let i = row * g.cols + col;
        (i < self.tiles.len()).then_some(i)
    }

    /// Marks tile `i` and brings it into view (`ms` = 0: at once, e.g. when the grid opens).
    pub fn select(&mut self, r: Rect, i: Option<usize>, ms: f32) {
        let i = i.filter(|&i| i < self.tiles.len());
        self.sel = i;
        let Some(i) = i else {
            self.ring_on = false;
            return;
        };
        let g = self.geo(r);
        if self.strip {
            if self.ring_on && ms > 0.0 { self.ring_x.to(i as f32, ms, Curve::Out3) } else { self.ring_x.set(i as f32) }
            self.ring_on = true;
            return;
        }
        let (x, y) = ((i % g.cols) as f32 * g.step_x, (i / g.cols) as f32 * g.row_h);
        if self.ring_on && ms > 0.0 {
            self.ring_x.to(x, ms, Curve::Out3);
            self.ring_y.to(y, ms, Curve::Out3);
        } else {
            self.ring_x.set(x);
            self.ring_y.set(y);
        }
        self.ring_on = true;
        self.sync(r);
        // into view, with a little air
        let top = PAD + y - 12.0;
        let bot = PAD + y + g.row_h - GAP + 12.0;
        let off = self.scroll.offset.target();
        let want = if top < off { top } else if bot > off + r.h { bot - r.h } else { off };
        let want = want.clamp(0.0, self.scroll.max);
        if (want - off).abs() > 0.5 {
            if ms > 0.0 { self.scroll.to(want, ms) } else { self.scroll.offset.set(want) }
        }
    }

    /// Puts tile `i`'s row in the middle of the view (the grid opening on the file on screen).
    pub fn center_on(&mut self, r: Rect, i: usize) {
        if self.strip {
            return;
        }
        self.sync(r);
        let g = self.geo(r);
        let y = PAD + (i / g.cols.max(1)) as f32 * g.row_h + self.tile / 2.0;
        self.scroll.offset.set((y - r.h / 2.0).clamp(0.0, self.scroll.max));
    }

    /// The marked tile after an arrow / page / home / end key.
    pub fn moved(&self, r: Rect, dx: i32, dy: i32, page: i32, end: i32) -> Option<usize> {
        let n = self.tiles.len();
        if n == 0 {
            return None;
        }
        let g = self.geo(r);
        let cols = if self.strip { 1 } else { g.cols } as i64;
        let Some(cur) = self.sel else { return Some(0) };
        let cur = cur as i64;
        let per_page = if self.strip { 1 } else { ((r.h / g.row_h).floor() as i64).max(1) };
        let mut i = cur + dx as i64 + dy as i64 * cols + page as i64 * per_page * cols;
        if end < 0 {
            i = 0;
        } else if end > 0 {
            i = n as i64 - 1;
        }
        // a step down from the last full row lands on the last tile; a step past either end stays
        if i >= n as i64 {
            i = if dy > 0 || page > 0 { if cur / cols < (n as i64 - 1) / cols { n as i64 - 1 } else { cur } } else { cur };
        }
        if i < 0 {
            i = if page < 0 { cur % cols } else { cur };
        }
        Some(i as usize)
    }

    pub fn set_tile(&mut self, r: Rect, tile: f32, ms: f32) {
        // keep the row in the middle of the view in the middle
        let g0 = self.geo(r);
        let mid_row = ((self.scroll.offset.target() + r.h / 2.0 - PAD) / g0.row_h).max(0.0);
        let mid_i = (mid_row.floor() as usize) * g0.cols;
        self.tile = tile;
        if ms > 0.0 { self.tile_anim.to(tile, ms, Curve::Out3) } else { self.tile_anim.set(tile) }
        self.sync(r);
        let g = self.geo(r);
        let y = PAD + (mid_i / g.cols.max(1)) as f32 * g.row_h + g.row_h * mid_row.fract();
        self.scroll.offset.set((y - r.h / 2.0).clamp(0.0, self.scroll.max));
        // the mark at its new place; if the marked tile was near the view, it is brought fully into it
        let s = self.sel;
        self.ring_on = false;
        if let Some(i) = s {
            let (x, y) = ((i % g.cols) as f32 * g.step_x, (i / g.cols) as f32 * g.row_h);
            self.ring_x.set(x);
            self.ring_y.set(y);
            self.ring_on = true;
            let off = self.scroll.offset.target();
            if PAD + y + g.row_h > off - r.h * 0.5 && PAD + y < off + r.h * 1.5 {
                self.select(r, Some(i), 0.0);
            }
        }
    }

    fn paint(&mut self, ui: &mut Ui, id: Id, r: Rect, out: &mut Vec<Cmd>) {
        let t = ui.theme.clone();
        let press = ui.nodes[id].press.get();
        self.sync(r);
        let g = self.geo(r);
        let n = self.tiles.len();
        let off = if self.strip { self.ring_x.get() } else { self.scroll.offset.get().clamp(0.0, self.scroll.max.max(0.0)) };
        let (first, last) = self.visible(r, 0.0);
        // the size change glides: tiles are drawn scaled about their own middle until it settles
        let k = if self.tile > 0.0 { self.tile_anim.get() / self.tile } else { 1.0 };
        if self.strip {
            // soft ends: where the row goes on past an end of the band, its tiles fade out there instead of being
            // cut (nothing fades at an end the row stops before)
            let f = crate::paint::SCROLL_FADE;
            let (x0, x1) = if n == 0 { (r.x, r.r()) } else { (self.tile_rect(&g, r, 0, off).x, self.tile_rect(&g, r, n - 1, off).r()) };
            out.push(Cmd::FadeClipX { r, left: (r.x - x0).clamp(0.0, f), right: (x1 - r.r()).clamp(0.0, f) });
        } else {
            let f = crate::paint::SCROLL_FADE;
            out.push(Cmd::FadeClip { r, top: off.clamp(0.0, f), bottom: (self.scroll.max - off).clamp(0.0, f) });
        }
        let rad = t.r_small.max(2.0).min(self.tile / 6.0) + if self.strip { 0.0 } else { 2.0 };
        let fade_ms = t.motion.ms(FADE_MS);
        let now = anim::clock();
        let cap = t.caption;
        let name_st = crate::text::TextStyle { align: 1, ..cap };
        let badge_st = crate::text::TextStyle { tnum: true, size: 11.0, weight: 600, ..cap };
        let base = Color { a: 1.0, ..t.window };
        let plate = crate::theme::over(t.text.alpha(0.07), base).alpha(if self.strip { 0.72 } else { 0.9 });
        for i in first..last.min(n) {
            let mut tr = self.tile_rect(&g, r, i, off);
            if (k - 1.0).abs() > 0.002 {
                let d = tr.w * (1.0 - k) / 2.0;
                tr = tr.inset(d);
            }
            let tl = &self.tiles[i];
            let is_hot = self.hot == Some(i);
            let is_sel = self.sel == Some(i);
            // the plate every tile sits on (what shows before its picture comes, and beside a picture that does
            // not fill the square)
            out.push(Cmd::Rect { r: tr, radius: rad, fill: plate });
            let mut op = if tl.thumb != 0 { 1.0 } else { 0.0 };
            if tl.thumb != 0 && fade_ms > 1.0 {
                op = (((now - tl.since) * 1000.0) as f32 / fade_ms).clamp(0.0, 1.0);
                if op < 1.0 {
                    anim::mark_active();
                }
            }
            if tl.thumb == 0 || op < 1.0 {
                let glyph = match tl.kind {
                    TileKind::Photo => '\u{E7F9}',
                    TileKind::Video => '\u{E714}',
                    TileKind::Music => '\u{EC4F}',
                };
                let sz = (self.tile * 0.26).clamp(14.0, 40.0);
                let l = ui.text.layout(&glyph.to_string(), crate::text::TextStyle { size: sz, ..t.icon }, f32::INFINITY);
                crate::paint::icon_at(out, &l, tr.cx(), tr.cy(), t.text2.alpha(0.55 * (1.0 - op)));
            }
            if tl.thumb != 0 {
                let dst = if self.cover || tl.tw <= 0.0 || tl.th <= 0.0 {
                    tr
                } else {
                    let s = (tr.w / tl.tw).min(tr.h / tl.th);
                    let (w, h) = (tl.tw * s, tl.th * s);
                    Rect::new(tr.x + (tr.w - w) / 2.0, tr.y + (tr.h - h) / 2.0, w, h)
                };
                out.push(Cmd::Thumb { id: tl.thumb, dst, radius: rad, cover: self.cover, opacity: op });
            }
            // a hairline keeps a dark picture's edge on a dark page (and a white one's on a light page)
            out.push(Cmd::Stroke { r: tr, radius: rad, color: t.text.alpha(0.10), width: 1.0 });
            // (from tile to tile it fades, like the buttons; the tiles were replaced under it: nothing left over)
            let (lit, going) = ui.lit(id, i as u32);
            let hover = if is_hot || going { lit } else { 0.0 };
            if hover > 0.01 {
                out.push(Cmd::Rect { r: tr, radius: rad, fill: Color::grey(1.0, 0.10 * hover * (1.0 - 0.5 * press)) });
                out.push(Cmd::Stroke { r: tr, radius: rad, color: t.text.alpha(0.45 * hover), width: 1.0 });
            }
            // videos: a small play badge bottom left (on the picture: fixed dark and white, like the length)
            if tl.kind == TileKind::Video && tl.thumb != 0 {
                let b = (self.tile * 0.18).round().clamp(16.0, 26.0);
                let m = (b * 0.25).round();
                let (cx, cy) = (tr.x + m + b / 2.0, tr.b() - m - b / 2.0);
                out.push(Cmd::Ellipse { cx, cy, rx: b / 2.0, ry: b / 2.0, fill: Color::grey(0.0, 0.62 * op) });
                // a play triangle (drawn: sharp at any size, the same in every look)
                let s = b * 0.2;
                out.push(Cmd::Tri { a: (cx - s * 0.75, cy - s * 1.1), b: (cx - s * 0.75, cy + s * 1.1), c: (cx + s * 1.15, cy), color: Color::grey(1.0, 0.96 * op) });
            }
            if !tl.badge.is_empty() && self.tile * k >= 88.0 && !self.strip {
                let l = ui.text.layout(&tl.badge, badge_st, f32::INFINITY);
                let br = Rect::new(tr.r() - l.w - 16.0, tr.b() - 24.0, l.w + 10.0, 18.0);
                out.push(Cmd::Rect { r: br, radius: 9.0, fill: Color::grey(0.0, 0.66) });
                out.push(Cmd::Text { layout: l.layout.clone(), x: (br.x + 5.0).round(), y: (br.y + (br.h - l.h) / 2.0).round(), color: Color::grey(1.0, 0.96) });
            }
            if self.names && !self.strip {
                let l = ui.text.layout(&tl.name, name_st, tr.w + 6.0);
                let col = if is_sel || is_hot { t.text } else { t.text.mix(t.text2, 0.45) };
                // the search's words, where the name has them: a soft plate behind those letters
                if !self.marks.is_empty() {
                    let (x0, y0) = (tr.x - 3.0, (tr.b() + 5.0).round());
                    for (st, len) in find_marks(&tl.name, &self.marks) {
                        for (mx, my, mw, mh) in crate::text::TextSys::range_rects(&l.layout.0, st, len) {
                            // (a part cut away by the "..." has no place: skipped)
                            let m = Rect::new(x0 + mx - 1.0, y0 + my, mw + 2.0, mh).intersect(&Rect::new(x0, y0, tr.w + 6.0, mh));
                            if m.w > 2.0 && m.h > 2.0 {
                                out.push(Cmd::Rect { r: m, radius: 3.0, fill: t.text.alpha(0.22) });
                            }
                        }
                    }
                }
                crate::paint::text(out, &l, tr.x - 3.0, (tr.b() + 5.0).round(), col);
            }
        }
        // the mark: a ring around the file on screen / the tile the keys are on
        if self.ring_on && self.sel.is_some() {
            let rr = if self.strip {
                Rect::new(r.cx() - self.tile / 2.0, r.y + (r.h - self.tile) / 2.0, self.tile, self.tile)
            } else {
                Rect::new(g.x0 + self.ring_x.get(), r.y + PAD + self.ring_y.get() - off, self.tile, self.tile)
            };
            let o = rr.inset(-3.0);
            // the look cards' ring rule: the text colour where the accent is a white light or an inverse fill,
            // else the accent (its stand-in when the accent would not show)
            let col = if t.glows || t.select_inverse { t.text } else { t.accent_fg };
            out.push(Cmd::Stroke { r: o, radius: rad + 3.0, color: col, width: 2.0 });
        }
        out.push(Cmd::Unopacity);
    }
}

/// Where `name` contains one of `words` (lower case), whatever the case: (start, length) in UTF-16 units, as
/// DirectWrite counts.
pub fn find_marks(name: &str, words: &[String]) -> Vec<(u32, u32)> {
    let low = |c: char| c.to_lowercase().next().unwrap_or(c);
    let chars: Vec<char> = name.chars().collect();
    let lc: Vec<char> = chars.iter().map(|c| low(*c)).collect();
    let mut at = Vec::with_capacity(chars.len() + 1);
    let mut p = 0u32;
    for c in &chars {
        at.push(p);
        p += c.len_utf16() as u32;
    }
    at.push(p);
    let mut out = Vec::new();
    for w in words {
        let wc: Vec<char> = w.chars().map(low).collect();
        if wc.is_empty() {
            continue;
        }
        let mut i = 0;
        while i + wc.len() <= lc.len() {
            if lc[i..i + wc.len()] == wc[..] {
                out.push((at[i], at[i + wc.len()] - at[i]));
                i += wc.len();
            } else {
                i += 1;
            }
        }
    }
    out
}

/// Paints a grid node (called by paint.rs).
pub fn paint(ui: &mut Ui, id: Id, out: &mut Vec<Cmd>) {
    let r = ui.nodes[id].rect;
    if !matches!(ui.nodes[id].kind, Kind::Grid(_)) {
        return;
    }
    let Kind::Grid(mut g) = std::mem::replace(&mut ui.nodes[id].kind, Kind::Spacer) else { return };
    g.paint(ui, id, r, out);
    ui.nodes[id].kind = Kind::Grid(g);
}
