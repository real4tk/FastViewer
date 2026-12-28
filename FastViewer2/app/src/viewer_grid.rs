// "All files" (the grid) and the thumbnail strip (phase 4a). The drawing and layout live in grid.rs (one control
// that only handles the tiles on screen), the pictures in thumbs.rs (Windows' thumbnail cache on its own threads).
// This file is the screen around them: the page with its header (back, folder and count, search, sort, names,
// size), the keys, which thumbnails are asked for and let go, lengths for the badges and the sort by length.
//
// Memory: a tile is a small record (name, a few numbers). Thumbnails are held only for what is on screen plus one
// screen each way (asked for) and let go beyond two screens, at exactly the tile's size in pixels.
use super::*;
use crate::util::ClampOk;
use crate::grid::{Grid, Tile, TileKind};
use crate::thumbs;

pub(super) const GRID_SIZES: [f32; 3] = [104.0, 150.0, 220.0];
const SIZE_NAMES: [&str; 3] = ["Small", "Medium", "Large"];
/// (menu text, the button's short text), in gridSort= order (1.x's values).
const SORTS: [(&str, &str); 8] = [("Folder order", "Folder order"), ("Name", "Name"), ("Newest first", "Newest"), ("Oldest first", "Oldest"), ("Largest first", "Largest"), ("Smallest first", "Smallest"), ("Longest first", "Longest"), ("Shortest first", "Shortest")];
const M_SORT: u32 = 7100;
const M_SIZE: u32 = 7120;
const I_BACK: char = '\u{E72B}';
const I_SEARCH: char = '\u{E721}';
const I_SORT: char = '\u{E8CB}';
/// The strip's tile (DIPs) and the band it sits in.
pub(super) const STRIP_TILE: f32 = 48.0;
const STRIP_H: f32 = 60.0;

#[derive(Default)]
pub struct GridUi {
    pub page: Option<Id>,
    /// The video or song All files paused when it opened: it plays on when the grid closes back to it.
    resume: Option<PathBuf>,
    /// Build the header again at the next resize check (a language switch).
    rebuild_header: bool,
    pub node: Id,
    back: Id,
    title: Id,
    count: Id,
    pub(super) search: Id,
    sort_btn: Id,
    names_btn: Id,
    size_btn: Id,
    empty: Option<Id>,
    /// The header was built for a narrow window (the search box on its own row; icon-only buttons).
    narrow: (bool, bool),
    pub query: String,
    query_due: Option<f64>,
    /// Thumbnails asked for: picture id -> tile.
    asked: HashMap<u32, usize>,
    /// What the last feed covered (first, last, pixels): nothing new to ask while it is the same.
    fed: (usize, usize, u32),
    /// The sort by length waits for lengths still being read.
    lengths_wait: bool,
    /// Filled again because lengths came in (nothing else changed), and the files asked for since the last other fill.
    lengths_in: bool,
    lengths_tried: std::collections::HashSet<PathBuf>,
    len_asked: std::collections::HashSet<PathBuf>,
    // ---- the thumbnail strip
    pub strip: Option<Id>,
    strip_asked: HashMap<u32, usize>,
    strip_fed: (usize, usize, u32),
    /// Thumbnails for the strip wait until switching has stopped for a moment.
    strip_due: Option<f64>,
    /// The strip was just built with the bars: its tiles are filled at the next timer.
    strip_fill_due: bool,
    /// Pictures of a strip that was rebuilt, to let go.
    strip_dead: Vec<u32>,
    /// The strip's tiles while the bars are being rebuilt.
    strip_keep: Option<Box<Grid>>,
}

fn kind_of(p: &Path) -> TileKind {
    match files::media_of(p) {
        Some(Media::Video) => TileKind::Video,
        Some(Media::Music) => TileKind::Music,
        _ => TileKind::Photo,
    }
}

/// Thumbnail pixels for a tile of `dips` at this scale (in steps of 16, like 1.x: fewer different sizes cached).
fn thumb_px(dips: f32, scale: f32) -> u32 {
    (((dips * scale / 16.0).ceil() * 16.0) as u32).clamp(16, 1024)
}

impl Viewer {
    pub(super) fn grid_open(&self) -> bool {
        self.grid.page.is_some()
    }

    fn grid_layout_kind(w: f32) -> (bool, bool) {
        (w < 860.0, w < 600.0)
    }

    /// All files in the folder: opens on the file on screen (marked, in the middle).
    pub(super) fn open_grid(&mut self, c: &mut Ctx) {
        if self.grid.page.is_some() || self.files.is_empty() || self.vid.mini {
            return;
        }
        fvhealth::count(fvhealth::Fun::Grid);
        if self.settings_page.is_some() {
            self.close_settings(c.ui);
        }
        if self.slide.is_some() {
            self.toggle_slideshow(c);
        }
        // a playing video pauses (it would play on unseen behind the grid)
        // (pointing at the subtitles may have paused it already)
        self.grid.resume = self.words_to_grid(c);
        if self.vid.player.as_ref().map(|p| p.playing()).unwrap_or(false) {
            self.toggle_play(c);
            self.grid.resume = self.vid.file.clone();
        }
        self.pops_close(c.ui);
        self.toggle_info(c.ui, false);
        self.grid.query.clear();
        self.grid.query_due = None;
        self.build_grid_page(c);
        self.grid_fill(c, true);
        let ui = &mut *c.ui;
        let mo = ui.theme.motion.clone();
        // the page settles out of the picture: it starts a little blown up about the picture's own tile
        ui.layout();
        let zoom = self.grid_zoom(ui, self.grid_tile_box(ui, None), self.pic_box(ui));
        if let Some(page) = self.grid.page {
            let l = ui.layer(page);
            l.opacity.set(0.0);
            l.opacity.to_comp(1.0, mo.ms(mo.normal), Curve::Out3);
            if let Some((sc, o)) = zoom {
                l.origin = o;
                l.scale.set(sc);
                l.scale.to_comp(1.0, mo.ms(mo.normal), Curve::Out3);
            }
        }
        ui.toasts_low = true;
        self.sync_hidden(ui);
        self.settings_blur(ui);
    }

    fn build_grid_page(&mut self, c: &mut Ctx) {
        let ui = &mut *c.ui;
        let root = ui.root;
        let fill = if ui.theme.glass == crate::theme::Glass::Clear { Fill::VeilAll } else { Fill::Backdrop };
        let top_pad = (ui.menu_top + 6.0).max(56.0);
        let page = ui.add(root, Kind::Panel { fill, radius: 0.0, edge: false, shadow: false }, Style::col().pad(0.0, top_pad, 0.0, 0.0).abs_edges(Align::Stretch, Align::Stretch, 0.0, 0.0, 0.0, 0.0));
        ui.set_name(page, fvlang::t("grid.title"), "");
        // under the window's top bar, like Settings
        {
            let top = self.ch.top;
            let kids = &mut ui.nm(root).children;
            if let Some(pos) = kids.iter().position(|&k| k == page) {
                kids.remove(pos);
                let at = kids.iter().position(|&k| k == top).unwrap_or(kids.len());
                kids.insert(at, page);
            }
        }
        ui.make_layer(page, 0.0);
        let (narrow, tiny) = Self::grid_layout_kind(ui.w);
        self.grid.narrow = (narrow, tiny);
        let header = ui.add(page, Kind::Spacer, Style::row().w(Size::Fill(1.0)).align(Align::Center).gap(8.0).pad(12.0, 0.0, 16.0, 8.0));
        let back = ui.add(header, Kind::Button { label: String::new(), icon: Some(I_BACK), look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(36.0)).h(Size::Px(36.0)));
        ui.set_name(back, fvlang::t("grid.back"), fvlang::t("grid.backTip"));
        let folder = self.folder.as_ref().map(|f| files::name(f)).filter(|n| !n.is_empty()).unwrap_or_else(|| fvlang::t("grid.title").into());
        let title = ui.add(header, Kind::Label { text: folder, role: TextRole::Subtitle, wrap: false }, Style::leaf());
        let count = ui.add(header, Kind::Label { text: String::new(), role: TextRole::Secondary, wrap: false }, Style::leaf().pad(4.0, 3.0, 0.0, 0.0));
        ui.add(header, Kind::Spacer, Style::leaf().w(Size::Fill(1.0)).h(Size::Px(1.0)));
        let mut tb = crate::textbox::TextBox::new(fvlang::t("grid.search"));
        tb.text = self.grid.query.clone();
        tb.caret = tb.text.len();
        tb.anchor = tb.caret;
        tb.icon = Some(I_SEARCH);
        tb.clear = true;
        let mut tbo = Some(tb);
        let search = if narrow { None } else { Some(ui.add(header, Kind::TextBox(Box::new(tbo.take().unwrap())), Style::leaf().w(Size::Px(220.0)).h(Size::Px(34.0)))) };
        let btn = |ui: &mut Ui, label: &str, icon: char, name: &str, tip: &str| -> Id {
            let b = ui.add(header, Kind::Button { label: if tiny { String::new() } else { label.into() }, icon: Some(icon), look: BtnLook::Standard, toggle: None, on: Anim::new(0.0) }, if tiny { Style::leaf().w(Size::Px(40.0)).h(Size::Px(34.0)) } else { Style::leaf().h(Size::Px(34.0)) });
            ui.set_name(b, name, tip);
            b
        };
        let sort_btn = btn(ui, fvlang::tr_from(&["sort.*Short"], SORTS[self.s.grid_sort.min(7) as usize].1), I_SORT, fvlang::t("grid.sort"), fvlang::t("grid.sortTip"));
        let names_on = self.s.grid_names;
        let names_btn = ui.add(header, Kind::Button { label: if tiny { String::new() } else { fvlang::t("grid.names").into() }, icon: Some('\u{E8D2}'), look: BtnLook::Standard, toggle: Some(names_on), on: Anim::new(if names_on { 1.0 } else { 0.0 }) }, if tiny { Style::leaf().w(Size::Px(40.0)).h(Size::Px(34.0)) } else { Style::leaf().h(Size::Px(34.0)) });
        ui.set_name(names_btn, fvlang::t("grid.names"), if names_on { fvlang::t("grid.hideNames") } else { fvlang::t("grid.showNames") });
        let size_btn = btn(ui, fvlang::tr_from(&["grid."], SIZE_NAMES[self.s.grid_size.min(2) as usize]), I_GRID, fvlang::t("grid.size"), fvlang::t("grid.sizeTip"));
        let search = search.unwrap_or_else(|| {
            let row = ui.add(page, Kind::Spacer, Style::row().w(Size::Fill(1.0)).pad(16.0, 0.0, 16.0, 8.0));
            ui.add(row, Kind::TextBox(Box::new(tbo.take().unwrap())), Style::leaf().w(Size::Fill(1.0)).h(Size::Px(34.0)))
        });
        ui.set_name(search, fvlang::t("grid.search"), fvlang::t("grid.searchTip"));
        let tile = GRID_SIZES[self.s.grid_size.min(2) as usize] - crate::grid::GAP;
        let g = Grid::new(tile, self.s.grid_names, false);
        let node = ui.add(page, Kind::Grid(Box::new(g)), Style::leaf().w(Size::Fill(1.0)).h(Size::Fill(1.0)));
        ui.set_name(node, fvlang::t("grid.files"), "");
        self.grid.page = Some(page);
        self.grid.node = node;
        self.grid.back = back;
        self.grid.title = title;
        self.grid.count = count;
        self.grid.search = search;
        self.grid.sort_btn = sort_btn;
        self.grid.names_btn = names_btn;
        self.grid.size_btn = size_btn;
        self.grid.empty = None;
        self.grid.fed = (0, 0, 0);
        ui.layout();
    }

    /// Closes the grid (a picked file is shown by the caller).
    pub(super) fn close_grid(&mut self, c: &mut Ctx) {
        self.close_grid_to(c, None);
    }

    /// The picture's box on screen now (the middle of the stage when nothing with a size is shown).
    fn pic_box(&self, ui: &Ui) -> crate::util::Rect {
        let r = ui.n(self.stage).rect;
        if let Kind::Image { w, h, rot, zoom, px, py, .. } = &ui.n(self.stage).kind {
            if *w > 0.0 && *h > 0.0 {
                let sc = self.fit_scale(ui) * zoom.target();
                let odd = ((rot.target() / 90.0).round() as i32).rem_euclid(2) == 1;
                let (dw, dh) = if odd { (h * sc, w * sc) } else { (w * sc, h * sc) };
                return crate::util::Rect::new(r.cx() + px.target() - dw / 2.0, r.cy() + py.target() - dh / 2.0, dw, dh);
            }
        }
        let m = r.w.min(r.h) * 0.8;
        crate::util::Rect::new(r.cx() - m / 2.0, r.cy() - m / 2.0, m, m)
    }

    /// The box of the tile that shows `file` (None = the marked tile); empty if it has none.
    fn grid_tile_box(&self, ui: &Ui, file: Option<usize>) -> crate::util::Rect {
        let node = self.grid.node;
        if self.grid.page.is_none() || !ui.alive(node) {
            return crate::util::Rect::default();
        }
        match &ui.n(node).kind {
            Kind::Grid(g) => g.tile_box(ui.n(node).rect, file.map(|f| g.tiles.iter().position(|t| t.file == f)).unwrap_or(g.sel)),
            _ => crate::util::Rect::default(),
        }
    }

    /// The grid's zoom between a picture and its tile (1.x: "the picture shrinks into its tile, a picked file grows
    /// out of it"): the whole page is scaled about the point that would lay the tile on the picture, but only part
    /// of the way (a page blown up 7 times is a blur): enough to see where the picture went, or comes from.
    /// Returns the scale at the far end and the point; None = no zoom (reduced animations, no tile).
    fn grid_zoom(&self, ui: &Ui, tile: crate::util::Rect, pic: crate::util::Rect) -> Option<(f32, (f32, f32))> {
        let mo = &ui.theme.motion;
        if tile.w < 8.0 || !mo.moves() {
            return None;
        }
        let full = (pic.w.min(pic.h) / tile.w).clamp(1.0, 16.0);
        if full < 1.3 {
            return None;
        }
        let o = ((pic.cx() - full * tile.cx()) / (1.0 - full), (pic.cy() - full * tile.cy()) / (1.0 - full));
        let part = 1.0 + 0.3 * full.ln() * mo.distance.clamp(0.3, 1.5);
        Some((part.min(full), o))
    }

    /// Closes the grid; `to` = the file a tile was picked for (the page zooms towards that tile), None = back to the
    /// file on screen (towards the marked tile).
    pub(super) fn close_grid_to(&mut self, c: &mut Ctx, to: Option<usize>) {
        if self.grid.page.is_none() {
            return;
        }
        let zoom = {
            let ui = &*c.ui;
            let st = ui.n(self.stage).rect;
            let m = st.w.min(st.h) * 0.8;
            // (a picked file's own shape is not known yet: the middle of the stage stands in for it)
            let pic = if to.is_some() { crate::util::Rect::new(st.cx() - m / 2.0, st.cy() - m / 2.0, m, m) } else { self.pic_box(ui) };
            self.grid_zoom(ui, self.grid_tile_box(ui, to), pic)
        };
        let Some(page) = self.grid.page.take() else { return };
        // back to the file that was playing (Esc, Back, its own tile): it plays on (agent round, 19 Dec 2026; leaving
        // All files resumes playing if it was playing); `--grid-resume-old` = stays paused
        if let Some(f) = self.grid.resume.take().filter(|_| !util::flag("--grid-resume-old")) {
            let back = to.map(|i| self.files.get(i).map(|e| e.path == f).unwrap_or(false)).unwrap_or(true);
            if back && self.vid.file.as_ref() == Some(&f) && self.vid.player.as_ref().is_some_and(|p| !p.playing()) {
                self.toggle_play(c);
            }
        }
        for (id, _) in self.grid.asked.drain() {
            thumbs::release(id, &c.gfx.tx);
        }
        thumbs::request_lengths(&[], self.hwnd, true);
        self.grid.len_asked.clear();
        self.grid.lengths_wait = false;
        self.grid.query_due = None;
        let ui = &mut *c.ui;
        if ui.focus == Some(self.grid.search) {
            ui.set_focus(None);
        }
        if ui.open_menu.is_some() {
            ui.close_menu();
        }
        // its thumbnails are gone: the tiles must not be drawn with them while the page fades
        if let Kind::Grid(g) = &mut ui.nm(self.grid.node).kind {
            for t in g.tiles.iter_mut() {
                t.thumb = 0;
                t.req = 0;
            }
        }
        let mo = ui.theme.motion.clone();
        let ms = mo.ms(mo.fast);
        if ms > 1.0 {
            let l = ui.layer(page);
            l.closing = true;
            l.opacity.to_comp(0.0, ms, Curve::Out3);
            if let Some((sc, o)) = zoom {
                l.origin = o;
                l.scale.to_comp(sc, ms, Curve::Out3);
            }
        } else {
            ui.remove(page);
        }
        ui.toasts_low = false;
        self.sync_hidden(ui);
        self.settings_blur(ui);
        self.last_activity = anim::now();
    }

    /// The tiles: the files that match the search, in the chosen order. `open` = the grid just opened (the file on
    /// screen goes to the middle); else the marked file stays marked.
    fn grid_fill(&mut self, c: &mut Ctx, open: bool) {
        let Some(_) = self.grid.page else { return };
        let node = self.grid.node;
        for (id, _) in self.grid.asked.drain() {
            thumbs::release(id, &c.gfx.tx);
        }
        self.grid.fed = (0, 0, 0);
        let words: Vec<String> = self.grid.query.to_lowercase().split_whitespace().map(|s| s.to_string()).collect();
        let mut idx: Vec<usize> = (0..self.files.len())
            .filter(|&i| {
                if words.is_empty() {
                    return true;
                }
                let n = files::name(&self.files[i].path).to_lowercase();
                words.iter().all(|w| n.contains(w.as_str()))
            })
            .collect();
        let sort = self.s.grid_sort.min(7);
        let f = &self.files;
        // lengths (sorts 6 and 7): the ones read so far; the rest are asked for and the grid is filled again
        let mut missing: Vec<PathBuf> = Vec::new();
        // (a file still growing never has the size its length was read at: asked for once per listing, then the length
        // it had; it was read over and over, and the grid filled again each time. Code review, 21 Dec 2026)
        if !std::mem::take(&mut self.grid.lengths_in) || util::flag("--grid-grow-old") {
            self.grid.lengths_tried.clear();
        }
        let mut tried = std::mem::take(&mut self.grid.lengths_tried);
        let mut len_of = |i: usize| -> Option<f64> {
            let e = &f[i];
            if kind_of(&e.path) == TileKind::Photo { Some(0.0) } else { thumbs::length(&e.path, e.size).or_else(|| if tried.insert(e.path.clone()) { None } else { thumbs::length_then(&e.path) }) }
        };
        let shuffling = self.sorted.is_some();
        // shuffling: the grid starts from the folder's own order for every sort (the sorts below are stable, so equal
        // files stay in folder order too). 1.x: "with shuffle on the grid stays in folder order"; until 1 Dec 2026
        // only "Folder order" did, the other sorts started from the shuffled list.
        if let Some(rank) = self.folder_rank() {
            idx.sort_by_key(|&i| rank.get(&f[i].path).copied().unwrap_or(usize::MAX));
        }
        match sort {
            1 => idx.sort_by_cached_key(|&i| files::name_key(&files::name(&f[i].path))),
            2 => idx.sort_by(|&a, &b| f[b].modified.cmp(&f[a].modified)),
            3 => idx.sort_by(|&a, &b| f[a].modified.cmp(&f[b].modified)),
            4 => idx.sort_by(|&a, &b| f[b].size.cmp(&f[a].size)),
            5 => idx.sort_by(|&a, &b| f[a].size.cmp(&f[b].size)),
            6 | 7 => {
                // (looked up once per file: more lengths come in while this sorts)
                let mut lens = vec![None; f.len()];
                for &i in &idx {
                    match len_of(i) {
                        Some(l) => lens[i] = Some(l).filter(|l| *l >= 0.5),
                        None => missing.push(f[i].path.clone()),
                    }
                }
                // files without a length last, in folder order (stable sort)
                idx.sort_by(|&a, &b| match (lens[a], lens[b]) {
                    (Some(x), Some(y)) => if sort == 6 { y.total_cmp(&x) } else { x.total_cmp(&y) },
                    (Some(_), None) => std::cmp::Ordering::Less,
                    (None, Some(_)) => std::cmp::Ordering::Greater,
                    (None, None) => std::cmp::Ordering::Equal,
                });
            }
            _ => {}
        }
        self.grid.lengths_tried = tried;
        self.grid.lengths_wait = !missing.is_empty();
        if !missing.is_empty() {
            missing.reverse(); // the first files are read first (taken from the end)
            thumbs::request_lengths(&missing, self.hwnd, false);
        }
        let cur = self.cur.clone();
        let ui = &mut *c.ui;
        let r = ui.n(node).rect;
        let total = self.files.len();
        let shown = idx.len();
        let mut marked_file: Option<usize> = None;
        // the marked file, by its name: its number in the list is another file's once files came or went (code review,
        // 21 Dec 2026: Enter and Delete then took the wrong one). Gone itself: the one that took its place.
        let mut stayed = false;
        if let Kind::Grid(g) = &mut ui.nm(node).kind {
            if let Some((s, t)) = g.sel.filter(|_| !open).and_then(|s| g.tiles.get(s).map(|t| (s, t))) {
                let same = if util::flag("--grid-mark-old") { Some(t.file) } else { f.iter().position(|e| e.path.file_name().is_some_and(|n| n.to_string_lossy() == t.name.as_str())) };
                stayed = same.is_some();
                marked_file = same.or_else(|| idx.get(s.min(idx.len().saturating_sub(1))).copied());
            }
            g.marks = words.clone();
            let want = marked_file.or_else(|| cur.as_ref().and_then(|p| f.iter().position(|e| &e.path == p)));
            g.tiles = idx
                .iter()
                .map(|&i| {
                    let e = &f[i];
                    let kind = kind_of(&e.path);
                    let badge = if kind == TileKind::Photo { String::new() } else { thumbs::length(&e.path, e.size).filter(|l| *l >= 1.0).map(crate::grid::clock_text).unwrap_or_default() };
                    Tile { name: files::name(&e.path), kind, thumb: 0, tw: 0.0, th: 0.0, req: 0, failed: false, since: 0.0, badge, file: i }
                })
                .collect();
            g.hot = None;
            g.pressed = None;
            g.sync(r);
            let at = want.and_then(|w| g.tiles.iter().position(|t| t.file == w)).or(if g.tiles.is_empty() { None } else { Some(0) });
            g.select(r, None, 0.0);
            if open {
                if let Some(a) = at {
                    g.center_on(r, a);
                }
            } else if marked_file.is_none() {
                g.scroll.offset.set(0.0);
            }
            g.select(r, at, 0.0);
        }
        let _ = stayed;
        // the count beside the folder's name
        let what = |n: usize| -> String {
            let key = match self.s.show {
                2 => "grid.photos",
                3 => "grid.videos",
                4 => "grid.songs",
                _ => "grid.items",
            };
            fvlang::tn(key, n as i64, &[])
        };
        let mut text = if words.is_empty() { what(total) } else { fvlang::tn("grid.matches", (shown) as i64, &[("total", &total.to_string()), ("query", &(self.grid.query.trim().chars().take(40).collect::<String>()).to_string())]) };
        if self.grid.lengths_wait {
            text += fvlang::t("grid.gettingLengths");
        }
        if shuffling {
            text += fvlang::t("grid.shuffleStays");
        }
        ui.set_text(self.grid.count, &text);
        // (2.0.0 final check: a search's count that doesn't fit the header of a narrow window: "0 / 6")
        if !words.is_empty() && !util::flag("--set-fit-old") {
            if let Some(hd) = ui.n(self.grid.count).parent {
                if ui.measure(hd, f32::INFINITY, 40.0).0 > ui.w {
                    ui.set_text(self.grid.count, &format!("{shown} / {total}"));
                }
            }
        }
        // nothing to show: a quiet empty state in the middle
        if let Some(e) = self.grid.empty.take() {
            ui.remove(e);
        }
        if shown == 0 {
            let page = self.grid.page.unwrap();
            let e = ui.add(page, Kind::Spacer, Style::col().align(Align::Center).gap(8.0).abs(Align::Center, Align::Center, 0.0, 20.0));
            ui.add(e, Kind::Label { text: I_SEARCH.to_string(), role: TextRole::BigIcon, wrap: false }, Style::leaf());
            ui.add(e, Kind::Spacer, Style::leaf().h(Size::Px(4.0)));
            let q: String = self.grid.query.trim().chars().take(40).collect();
            let (t1, t2) = if words.is_empty() { (fvlang::t("grid.emptyTitle").to_string(), fvlang::t("grid.emptyBody")) } else { (fvlang::tf("grid.noMatchTitle", &[("query", &q.to_string())]), fvlang::t("grid.noMatchBody")) };
            let mw = (ui.w - 48.0).clamp(160.0, 460.0);
            ui.add(e, Kind::Label { text: t1, role: TextRole::Subtitle, wrap: true }, Style::leaf().max_w(mw));
            ui.add(e, Kind::Label { text: t2.into(), role: TextRole::Secondary, wrap: true }, Style::leaf().max_w(mw));
            self.grid.empty = Some(e);
        }
        ui.touch(node);
        ui.a11y_dirty = true;
        ui.layout_dirty = true;
        self.grid_feed(c);
    }

    /// Asks for the thumbnails near what is on screen and lets go of the far ones (every frame while the grid is
    /// open: cheap, and nothing happens while the view stays where it is).
    /// The graphics card was lost: every thumbnail is asked for again.
    pub(super) fn grid_device_reset(&mut self, c: &mut Ctx) {
        let node = self.grid.node;
        for (id, i) in self.grid.asked.drain() {
            thumbs::release(id, &c.gfx.tx);
            if self.grid.page.is_some() && c.ui.alive(node) {
                if let Kind::Grid(g) = &mut c.ui.nm(node).kind {
                    if let Some(t) = g.tiles.get_mut(i) {
                        t.req = 0;
                        t.thumb = 0;
                        t.failed = false;
                    }
                }
            }
        }
        self.strip_fill(c); // (every tile asks again; it stayed empty: second code review, L5)
        self.grid.fed = (0, 0, 0);
        if self.grid.page.is_some() {
            self.grid_feed(c);
        }
    }

    pub(super) fn grid_feed(&mut self, c: &mut Ctx) {
        if self.grid.page.is_none() || util::flag("--grid-nofeed") {
            return;
        }
        let node = self.grid.node;
        let ui = &mut *c.ui;
        if !ui.alive(node) {
            return;
        }
        let r = ui.n(node).rect;
        let scale = ui.scale;
        let hwnd = self.hwnd;
        let files = &self.files;
        let Kind::Grid(g) = &mut ui.nm(node).kind else { return };
        if r.w <= 1.0 || r.h <= 1.0 || g.tiles.is_empty() {
            return;
        }
        let px = thumb_px(g.tile, scale);
        let (a, b) = g.visible(r, 1.0);
        if (a, b, px) == self.grid.fed {
            return;
        }
        self.grid.fed = (a, b, px);
        let (va, vb) = g.visible(r, 0.0);
        let mid = ((va + vb) / 2) as i32;
        let (ka, kb) = g.visible(r, 2.0);
        let far: Vec<(u32, usize)> = self.grid.asked.iter().filter(|(_, i)| **i < ka || **i >= kb).map(|(id, i)| (*id, *i)).collect();
        for (id, i) in far {
            thumbs::release(id, &c.gfx.tx);
            self.grid.asked.remove(&id);
            if let Some(t) = g.tiles.get_mut(i) {
                t.req = 0;
                t.thumb = 0;
                t.failed = false;
            }
        }
        let mut lens: Vec<PathBuf> = Vec::new();
        for i in a..b {
            let t = &mut g.tiles[i];
            let Some(e) = files.get(t.file) else { continue };
            if t.req == 0 && !t.failed {
                t.req = thumbs::request(&e.path, px, (i as i32 - mid).abs(), hwnd, &c.gfx.tx);
                self.grid.asked.insert(t.req, i);
            }
            if t.kind != TileKind::Photo && t.badge.is_empty() && i >= va && i < vb && !self.grid.len_asked.contains(&e.path) {
                self.grid.len_asked.insert(e.path.clone());
                lens.push(e.path.clone());
            }
        }
        // what is still waiting gets the new distances (the view moved)
        let asked = &self.grid.asked;
        thumbs::reprioritize(|id| asked.get(&id).map(|i| (*i as i32 - mid).abs()));
        if !lens.is_empty() && !self.grid.lengths_wait {
            lens.reverse();
            thumbs::request_lengths(&lens, hwnd, false);
        }
    }

    /// WM_APP_THUMB: thumbnails or lengths arrived.
    pub(super) fn thumb_msg(&mut self, c: &mut Ctx, what: usize) {
        if what == 1 {
            let got = thumbs::take_lengths(self.hwnd);
            if self.grid.page.is_none() || got.is_empty() {
                return;
            }
            if self.grid.lengths_wait {
                // the sort by length: fill again when the last one is in (a big folder: every 400 read)
                let left = thumbs::lengths_waiting(self.hwnd);
                if left == 0 || got.len() >= 400 {
                    self.grid.lengths_in = true;
                    self.grid_fill(c, false);
                }
                return;
            }
            let node = self.grid.node;
            let files = &self.files;
            let r = c.ui.n(node).rect;
            if let Kind::Grid(g) = &mut c.ui.nm(node).kind {
                let (a, b) = g.visible(r, 1.0);
                for t in g.tiles[a..b].iter_mut() {
                    if t.kind != TileKind::Photo && t.badge.is_empty() {
                        if let Some(l) = files.get(t.file).and_then(|e| thumbs::length(&e.path, e.size)).filter(|l| *l >= 1.0) {
                            t.badge = crate::grid::clock_text(l);
                        }
                    }
                }
            }
            c.ui.touch(node);
            return;
        }
        let now = anim::clock();
        let (mut grid_touched, mut strip_touched) = (false, false);
        for d in thumbs::take(self.hwnd) {
            if self.recent_thumb(c.ui, &d) {
                continue;
            }
            let (node, i) = if let Some(i) = self.grid.asked.get(&d.id) {
                grid_touched = true;
                (self.grid.node, *i)
            } else if let (Some(i), Some(s)) = (self.grid.strip_asked.get(&d.id), self.grid.strip) {
                strip_touched = true;
                (s, *i)
            } else {
                continue; // let go of meanwhile
            };
            if !c.ui.alive(node) {
                continue;
            }
            if let Kind::Grid(g) = &mut c.ui.nm(node).kind {
                if let Some(t) = g.tiles.get_mut(i).filter(|t| t.req == d.id) {
                    if d.ok {
                        t.thumb = d.id;
                        t.tw = d.w as f32;
                        t.th = d.h as f32;
                        t.since = now;
                    } else {
                        t.failed = true;
                    }
                }
            }
        }
        if grid_touched {
            c.ui.touch(self.grid.node);
        }
        if let (true, Some(s)) = (strip_touched, self.grid.strip) {
            c.ui.touch(s);
        }
    }

    /// The grid's own events; true = handled.
    pub(super) fn grid_event(&mut self, c: &mut Ctx, ev: &Ev) -> bool {
        // the strip: a click on a neighbour jumps to it
        if let (Ev::Select(id, i), Some(s)) = (ev, self.grid.strip) {
            if *id == s {
                let file = if let Kind::Grid(g) = &c.ui.n(s).kind { g.tiles.get(*i).map(|t| t.file) } else { None };
                if let Some(f) = file.filter(|f| Some(*f) != self.cur_index()) {
                    self.go_index(c, f);
                }
                return true;
            }
        }
        if self.grid.page.is_none() {
            return false;
        }
        let gu = &self.grid;
        match ev {
            Ev::Click(id) if *id == gu.back => {
                self.close_grid(c);
                true
            }
            Ev::Click(id) if *id == gu.sort_btn => {
                let cur = self.s.grid_sort.min(7);
                let mut items = Vec::new();
                for (i, (name, _)) in SORTS.iter().enumerate() {
                    let name = &fvlang::tr_from(&["sort."], name);
                    if [1, 2, 4, 6].contains(&i) {
                        items.push(MenuItem::sep());
                    }
                    items.push(MenuItem::check(M_SORT + i as u32, name, i as u32 == cur));
                }
                let kb = c.ui.focus_visible;
                c.ui.open_menu(*id, items, kb);
                true
            }
            Ev::Click(id) if *id == gu.size_btn => {
                let cur = self.s.grid_size.min(2);
                let items = SIZE_NAMES.iter().enumerate().map(|(i, n)| MenuItem::check(M_SIZE + i as u32, fvlang::tr_from(&["grid."], n), i as u32 == cur)).collect();
                let kb = c.ui.focus_visible;
                c.ui.open_menu(*id, items, kb);
                true
            }
            Ev::Toggle(id, on) if *id == gu.names_btn => {
                self.s.grid_names = *on;
                self.save();
                let node = self.grid.node;
                let r = c.ui.n(node).rect;
                c.ui.set_name(*id, fvlang::t("grid.names"), if *on { fvlang::t("grid.hideNames") } else { fvlang::t("grid.showNames") });
                if let Kind::Grid(g) = &mut c.ui.nm(node).kind {
                    g.names = *on;
                    let s = g.sel;
                    g.select(r, None, 0.0);
                    g.select(r, s, 0.0);
                }
                self.grid.fed = (0, 0, 0);
                c.ui.touch(node);
                true
            }
            Ev::Menu(_, item) if (M_SORT..M_SORT + 8).contains(item) => {
                self.s.grid_sort = item - M_SORT;
                self.save();
                self.grid_button_texts(c.ui);
                self.grid_fill(c, false);
                true
            }
            Ev::Menu(_, item) if (M_SIZE..M_SIZE + 3).contains(item) => {
                self.grid_set_size(c, (item - M_SIZE) as i32);
                true
            }
            Ev::Text(id) if *id == gu.search => {
                let q = if let Kind::TextBox(tb) = &c.ui.n(*id).kind { tb.text.clone() } else { String::new() };
                self.grid.query = q;
                self.grid.query_due = Some(anim::now() + 0.12);
                true
            }
            Ev::Submit(id) if *id == gu.search => {
                self.grid_apply_search(c);
                self.grid_pick(c);
                true
            }
            Ev::Select(id, i) if *id == gu.node => {
                let file = if let Kind::Grid(g) = &c.ui.n(*id).kind { g.tiles.get(*i).map(|t| t.file) } else { None };
                if let Some(f) = file {
                    self.grid_go(c, f);
                }
                true
            }
            // a right-click in the grid opens no file menu
            Ev::Context(..) => true,
            _ => false,
        }
    }

    fn grid_button_texts(&mut self, ui: &mut Ui) {
        if self.grid.narrow.1 {
            return; // icon-only buttons
        }
        let (sb, zb) = (self.grid.sort_btn, self.grid.size_btn);
        if let Kind::Button { label, .. } = &mut ui.nm(sb).kind {
            *label = fvlang::tr_from(&["sort.*Short"], SORTS[self.s.grid_sort.min(7) as usize].1).into();
        }
        if let Kind::Button { label, .. } = &mut ui.nm(zb).kind {
            *label = fvlang::tr_from(&["grid."], SIZE_NAMES[self.s.grid_size.min(2) as usize]).into();
        }
        ui.changed(sb);
        ui.changed(zb);
        ui.layout_dirty = true;
    }

    /// Small / Medium / Large (the menu, Ctrl + wheel): the tiles glide to their new size.
    pub(super) fn grid_set_size(&mut self, c: &mut Ctx, size: i32) {
        let size = size.clamp(0, 2) as u32;
        if size == self.s.grid_size {
            return;
        }
        self.s.grid_size = size;
        self.save();
        self.grid_button_texts(c.ui);
        let node = self.grid.node;
        let ui = &mut *c.ui;
        let r = ui.n(node).rect;
        let mo = ui.theme.motion.clone();
        let ms = if mo.moves() { mo.ms(mo.normal) } else { 0.0 };
        if let Kind::Grid(g) = &mut ui.nm(node).kind {
            g.set_tile(r, GRID_SIZES[size as usize] - crate::grid::GAP, ms);
            // other pixel sizes: the old thumbnails stay on screen until the new ones are in
        }
        // new thumbnails at the new size (the old ones are let go as theirs arrive: simplest is to ask again)
        for (id, i) in self.grid.asked.drain() {
            thumbs::release(id, &c.gfx.tx);
            if let Kind::Grid(g) = &mut c.ui.nm(node).kind {
                if let Some(t) = g.tiles.get_mut(i) {
                    t.req = 0;
                    t.thumb = 0;
                    t.failed = false;
                }
            }
        }
        self.grid.fed = (0, 0, 0);
        c.ui.touch(node);
        self.grid_feed(c);
    }

    fn grid_apply_search(&mut self, c: &mut Ctx) {
        if self.grid.query_due.take().is_some() {
            self.grid_fill(c, false);
        }
    }

    /// Opens the marked file.
    fn grid_pick(&mut self, c: &mut Ctx) {
        let node = self.grid.node;
        let file = if let Kind::Grid(g) = &c.ui.n(node).kind { g.sel.and_then(|s| g.tiles.get(s)).map(|t| t.file) } else { None };
        if let Some(f) = file {
            self.grid_go(c, f);
        }
    }

    fn grid_go(&mut self, c: &mut Ctx, file: usize) {
        let same = self.cur_index() == Some(file);
        self.close_grid_to(c, if same { None } else { Some(file) });
        if !same {
            self.go_index(c, file);
        }
    }

    /// Keys while the grid is open; everything is the grid's (nothing reaches the file behind it).
    pub(super) fn grid_key(&mut self, c: &mut Ctx, vk: u16, _shift: bool, ctrl: bool) -> bool {
        let k = VIRTUAL_KEY(vk);
        let in_search = c.ui.focus == Some(self.grid.search);
        if k == VK_ESCAPE {
            if c.ui.open_menu.is_some() {
                c.ui.close_menu();
            } else if in_search && !self.grid.query.is_empty() {
                let s = self.grid.search;
                if let Kind::TextBox(tb) = &mut c.ui.nm(s).kind {
                    tb.set("");
                }
                c.ui.touch(s);
                self.grid.query.clear();
                self.grid.query_due = None;
                self.grid_fill(c, false);
            } else if in_search {
                c.ui.set_focus(None);
            } else {
                self.close_grid(c);
            }
            return true;
        }
        if ctrl && k == VK_F {
            let s = self.grid.search;
            c.ui.set_focus(Some(s));
            if let Kind::TextBox(tb) = &mut c.ui.nm(s).kind {
                tb.anchor = 0;
                tb.caret = tb.text.len();
            }
            c.ui.touch(s);
            return true;
        }
        let (mut dx, mut dy, mut page, mut end) = (0, 0, 0, 0);
        match k {
            VK_LEFT if !in_search => dx = -1,
            VK_RIGHT if !in_search => dx = 1,
            VK_UP => dy = -1,
            VK_DOWN => dy = 1,
            VK_PRIOR => page = -1,
            VK_NEXT => page = 1,
            VK_HOME if !in_search => end = -1,
            VK_END if !in_search => end = 1,
            VK_RETURN | VK_SPACE if !in_search => {
                self.grid_pick(c);
                return true;
            }
            _ => {
                // the grid's own key closes it; every other key is swallowed (the search box has had its turn)
                if !in_search && self.key_is(vk, _shift, ctrl, "grid") {
                    self.close_grid(c);
                }
                return true;
            }
        }
        if in_search {
            self.grid_apply_search(c);
        }
        let node = self.grid.node;
        let ui = &mut *c.ui;
        let r = ui.n(node).rect;
        let mo = ui.theme.motion.clone();
        let ms = if mo.moves() { mo.ms(mo.fast) } else { 0.0 };
        if let Kind::Grid(g) = &mut ui.nm(node).kind {
            let to = g.moved(r, dx, dy, page, end);
            if to != g.sel {
                g.select(r, to, ms);
            }
        }
        ui.touch(node);
        ui.a11y_dirty = true;
        true
    }

    /// The search waits 120 ms after the last key.
    pub(super) fn grid_timers(&mut self, c: &mut Ctx, now: f64) {
        if self.grid.query_due.map(|t| now >= t - 0.005).unwrap_or(false) {
            self.grid.query_due = None;
            self.grid_fill(c, false);
        }
        if self.grid.strip_due.map(|t| now >= t - 0.005).unwrap_or(false) {
            self.grid.strip_due = None;
            if std::mem::take(&mut self.grid.strip_fill_due) {
                self.strip_fill(c);
            } else {
                for id in std::mem::take(&mut self.grid.strip_dead) {
                    thumbs::release(id, &c.gfx.tx);
                }
                self.strip_feed(c);
            }
        }
    }

    pub(super) fn grid_next_timer(&self) -> f64 {
        self.grid.query_due.unwrap_or(f64::INFINITY).min(self.grid.strip_due.unwrap_or(f64::INFINITY))
    }

    /// The folder's files changed (a file came, went or was renamed) or the window was resized.
    pub(super) fn grid_files_changed(&mut self, c: &mut Ctx) {
        if self.grid.page.is_some() {
            self.grid_fill(c, false);
        }
        self.strip_fill(c);
    }

    /// The language changed (4d): the open grid's header is built again in the new words, search and place kept.
    pub(super) fn grid_language(&mut self, c: &mut Ctx) {
        if self.grid.page.is_some() {
            self.grid.rebuild_header = true;
            self.grid_resized(c);
        }
    }

    pub(super) fn grid_resized(&mut self, c: &mut Ctx) {
        if self.grid.page.is_some() {
            if Self::grid_layout_kind(c.ui.w) != self.grid.narrow || std::mem::take(&mut self.grid.rebuild_header) {
                // the header changes shape: built again, the search and the place kept
                let node = self.grid.node;
                let (sel_file, off, focus) = match &c.ui.n(node).kind {
                    Kind::Grid(g) => (g.sel.and_then(|s| g.tiles.get(s)).map(|t| t.file), g.scroll.offset.target(), c.ui.focus == Some(self.grid.search)),
                    _ => (None, 0.0, false),
                };
                let page = self.grid.page.take().unwrap();
                for (id, _) in self.grid.asked.drain() {
                    thumbs::release(id, &c.gfx.tx);
                }
                c.ui.remove(page);
                self.build_grid_page(c);
                self.grid_fill(c, false);
                let node = self.grid.node;
                let r = c.ui.n(node).rect;
                if let Kind::Grid(g) = &mut c.ui.nm(node).kind {
                    let at = sel_file.and_then(|f| g.tiles.iter().position(|t| t.file == f));
                    g.scroll.offset.set(off.min(g.scroll.max));
                    g.select(r, None, 0.0);
                    g.select(r, at, 0.0);
                }
                if focus {
                    c.ui.set_focus(Some(self.grid.search));
                }
                self.sync_hidden(c.ui);
            } else {
                let node = self.grid.node;
                c.ui.layout();
                let r = c.ui.n(node).rect;
                if let Kind::Grid(g) = &mut c.ui.nm(node).kind {
                    let s = g.sel;
                    g.sync(r);
                    g.select(r, None, 0.0);
                    g.select(r, s, 0.0);
                }
            }
            self.grid.fed = (0, 0, 0);
            self.grid_feed(c);
        }
    }

    // ------------------------------------------------------------------ the thumbnail strip

    /// Where the strip sits above the look's bottom controls (DIPs from the window's bottom edge).
    pub(super) fn strip_bottom(&self, ui: &Ui) -> f32 {
        let av = self.is_av();
        match ui.theme.layout {
            Layout::Islands => if av { 16.0 + 86.0 + 10.0 } else { 16.0 + 52.0 + 10.0 },
            Layout::Ink => if av { 34.0 + 64.0 + 12.0 } else { 34.0 + 52.0 + 12.0 },
            Layout::Classic if ui.theme.photo_bar_full => if av { 58.0 + 44.0 + 8.0 } else { 48.0 + 8.0 },
            Layout::Classic => 24.0 + 56.0 + 10.0,
        }
    }

    /// The band's width: as wide as its tiles need (a folder of six files is a short band, not a bar across the
    /// picture), at most the window less the side arrows.
    fn strip_width(&self, ui: &Ui) -> f32 {
        let max = (ui.w - 2.0 * 76.0).clamp(120.0, 1100.0);
        let need = self.files.len().max(1) as f32 * (STRIP_TILE + 6.0) + 12.0 + 6.0;
        need.clamp_ok(STRIP_TILE + 24.0, max)
    }

    /// Builds the strip with the look's bars (build_bars calls it): a band of small pictures above the bottom
    /// controls, fading with them. Its tiles are filled at the next timer (the bars are rebuilt from many places).
    pub(super) fn build_strip(&mut self, ui: &mut Ui) {
        self.grid.strip = None;
        self.grid.strip_fed = (0, 0, 0);
        let kept = self.grid.strip_keep.take();
        if !self.s.strip || self.vid.mini {
            // the old strip's pictures are let go at the next chance (no graphics channel here)
            self.grid.strip_dead.extend(self.grid.strip_asked.drain().map(|(id, _)| id));
            self.grid.strip_due = if self.grid.strip_dead.is_empty() { None } else { Some(anim::now()) };
            return;
        }
        if kept.is_none() {
            self.grid.strip_dead.extend(self.grid.strip_asked.drain().map(|(id, _)| id));
            self.grid.strip_fill_due = true;
        }
        self.grid.strip_due = Some(anim::now());
        let bottom = self.strip_bottom(ui);
        let w = self.strip_width(ui);
        let ink = ui.theme.layout == Layout::Ink;
        let holder = ui.add(
            ui.root,
            Kind::Panel { fill: if ink { Fill::None } else { Fill::Glass }, radius: ui.theme.r_float.min(18.0), edge: !ink, shadow: !ink },
            Style::row().w(Size::Px(w)).h(Size::Px(STRIP_H)).pad(6.0, 0.0, 6.0, 0.0).abs(Align::Center, Align::End, 0.0, bottom),
        );
        ui.set_name(holder, fvlang::t("strip.name"), "");
        self.layer(ui, holder, 30.0, true);
        self.ch.file_only.push(holder);
        let g = kept.unwrap_or_else(|| Box::new(Grid::new(STRIP_TILE, false, true)));
        let node = ui.add(holder, Kind::Grid(g), Style::leaf().w(Size::Fill(1.0)).h(Size::Fill(1.0)));
        ui.set_name(node, fvlang::t("strip.tip"), "");
        self.grid.strip = Some(node);
        self.grid.strip_fed = (0, 0, 0);
    }

    /// Before the bars are rebuilt: the strip's tiles (with their pictures) are kept for the new strip.
    pub(super) fn strip_stash(&mut self, ui: &mut Ui) {
        let Some(node) = self.grid.strip.take().filter(|&n| ui.alive(n)) else { return };
        if let Kind::Grid(mut g) = std::mem::replace(&mut ui.nm(node).kind, Kind::Spacer) {
            g.hot = None;
            g.pressed = None;
            self.grid.strip_keep = Some(g);
        }
    }

    /// The strip's pictures are let go (before the bars are rebuilt, when it is switched off, when the window closes).
    pub(super) fn strip_drop(&mut self, c: &mut Ctx) {
        for (id, _) in self.grid.strip_asked.drain() {
            thumbs::release(id, &c.gfx.tx);
        }
        for id in self.grid.strip_dead.drain(..) {
            thumbs::release(id, &c.gfx.tx);
        }
        self.grid.strip_fed = (0, 0, 0);
    }

    /// The strip's tiles: every file in the viewer's order, the file on screen in the middle.
    pub(super) fn strip_fill(&mut self, c: &mut Ctx) {
        let Some(node) = self.grid.strip.filter(|&n| c.ui.alive(n)) else { return };
        self.strip_drop(c);
        let cur = self.cur_index();
        let w = self.strip_width(c.ui);
        let f = &self.files;
        let ui = &mut *c.ui;
        if let Some(h) = ui.n(node).parent {
            ui.nm(h).style.w = Size::Px(w);
            ui.layout_dirty = true;
        }
        ui.layout();
        let r = ui.n(node).rect;
        if let Kind::Grid(g) = &mut ui.nm(node).kind {
            g.tiles = f.iter().enumerate().map(|(i, e)| Tile { name: files::name(&e.path), kind: kind_of(&e.path), thumb: 0, tw: 0.0, th: 0.0, req: 0, failed: false, since: 0.0, badge: String::new(), file: i }).collect();
            g.hot = None;
            g.pressed = None;
            g.select(r, None, 0.0);
            g.select(r, cur, 0.0);
        }
        ui.touch(node);
        self.grid.strip_due = Some(anim::now() + 0.25);
    }

    /// Another file is on screen: the strip glides to it; its thumbnails wait until switching has stopped (250 ms),
    /// so switching stays as fast as without the strip.
    pub(super) fn strip_follow(&mut self, c: &mut Ctx) {
        let Some(node) = self.grid.strip.filter(|&n| c.ui.alive(n)) else { return };
        let cur = self.cur_index();
        let ui = &mut *c.ui;
        let r = ui.n(node).rect;
        let mo = ui.theme.motion.clone();
        if let Kind::Grid(g) = &mut ui.nm(node).kind {
            if g.tiles.len() != self.files.len() {
                return self.strip_fill(c);
            }
            // a short hop glides (up to 3 files, like 1.x); a far jump lands at once
            let far = match (g.sel, cur) {
                (Some(a), Some(b)) => (a as i64 - b as i64).abs() > 3,
                _ => true,
            };
            let ms = if far || !mo.moves() { 0.0 } else { mo.ms(180.0) };
            g.select(r, cur, ms);
        }
        ui.touch(node);
        self.grid.strip_due = Some(anim::now() + 0.25);
    }

    fn strip_feed(&mut self, c: &mut Ctx) {
        let Some(node) = self.grid.strip.filter(|&n| c.ui.alive(n)) else { return };
        let ui = &mut *c.ui;
        let r = ui.n(node).rect;
        let scale = ui.scale;
        let hwnd = self.hwnd;
        let files = &self.files;
        let Kind::Grid(g) = &mut ui.nm(node).kind else { return };
        if r.w <= 1.0 || g.tiles.is_empty() {
            return;
        }
        let px = thumb_px(STRIP_TILE, scale);
        let (a, b) = g.visible(r, 0.5);
        if (a, b, px) == self.grid.strip_fed {
            return;
        }
        self.grid.strip_fed = (a, b, px);
        let mid = g.sel.unwrap_or((a + b) / 2) as i32;
        let (ka, kb) = g.visible(r, 2.0);
        let far: Vec<(u32, usize)> = self.grid.strip_asked.iter().filter(|(_, i)| **i < ka || **i >= kb).map(|(id, i)| (*id, *i)).collect();
        for (id, i) in far {
            thumbs::release(id, &c.gfx.tx);
            self.grid.strip_asked.remove(&id);
            if let Some(t) = g.tiles.get_mut(i) {
                t.req = 0;
                t.thumb = 0;
                t.failed = false;
            }
        }
        for i in a..b {
            let t = &mut g.tiles[i];
            let Some(e) = files.get(t.file) else { continue };
            if t.req == 0 && !t.failed {
                // from the file on screen outwards
                t.req = thumbs::request(&e.path, px, 100_000 + (i as i32 - mid).abs(), hwnd, &c.gfx.tx);
                self.grid.strip_asked.insert(t.req, i);
            }
        }
    }

    /// The window's width changed: the band follows.
    pub(super) fn strip_resized(&mut self, c: &mut Ctx) {
        let Some(node) = self.grid.strip.filter(|&n| c.ui.alive(n)) else { return };
        let w = self.strip_width(c.ui);
        let ui = &mut *c.ui;
        if let Some(h) = ui.n(node).parent {
            ui.nm(h).style.w = Size::Px(w);
            ui.layout_dirty = true;
        }
        self.grid.strip_fed = (0, 0, 0);
        self.grid.strip_due = Some(anim::now() + 0.25);
    }

    /// Thumbnail strip on / off (its key, Settings).
    pub(super) fn toggle_strip(&mut self, c: &mut Ctx) {
        self.s.strip = !self.s.strip;
        self.save();
        self.strip_drop(c);
        self.build_chrome(c.ui);
        self.strip_fill(c);
        self.grid.strip_fill_due = false;
        c.ui.toast(if self.s.strip { fvlang::t("strip.on") } else { fvlang::t("strip.off") }, I_GRID);
    }

    // ------------------------------------------------------------------ tests
    /// Tests: the picture's box on screen (None when nothing with a size is shown).
    pub fn t_pic_box(&self, ui: &Ui) -> Option<crate::util::Rect> {
        self.shown_shape(ui).map(|_| self.pic_box(ui))
    }
    pub fn t_shown_shape(&self, ui: &Ui) -> Option<f32> {
        self.shown_shape(ui)
    }
    pub fn t_show_bars(&mut self, c: &mut Ctx, on: bool) {
        self.show_bars(c.ui, on);
    }
    pub fn t_grid(&self, ui: &Ui) -> String {
        let Some(_) = self.grid.page else { return "closed".into() };
        let node = self.grid.node;
        let r = ui.n(node).rect;
        match &ui.n(node).kind {
            Kind::Grid(g) => {
                let geo = g.geo(r);
                let (a, b) = g.visible(r, 0.0);
                let with = g.tiles.iter().filter(|t| t.thumb != 0).count();
                let failed = g.tiles.iter().filter(|t| t.failed).count();
                let badges = g.tiles.iter().filter(|t| !t.badge.is_empty()).count();
                format!(
                    "{} tiles, {} columns, tile {:.0}, on screen {}..{}, marked {:?} ({}), scroll {:.0} of {:.0}, thumbnails shown {} (asked {}, none {}), badges {}, first {:?}",
                    g.tiles.len(), geo.cols, g.tile, a, b, g.sel, g.sel.and_then(|s| g.tiles.get(s)).map(|t| t.name.clone()).unwrap_or_default(), g.scroll.offset.peek(), g.scroll.max, with, self.grid.asked.len(), failed, badges,
                    g.tiles.first().map(|t| t.name.clone())
                )
            }
            _ => "no grid".into(),
        }
    }
    /// The grid's tiles in order, by name.
    pub fn t_grid_order(&self, ui: &Ui) -> Vec<String> {
        if self.grid.page.is_none() {
            return Vec::new();
        }
        match &ui.n(self.grid.node).kind {
            Kind::Grid(g) => g.tiles.iter().map(|t| t.name.clone()).collect(),
            _ => Vec::new(),
        }
    }
    pub fn t_grid_size(&mut self, c: &mut Ctx, size: i32) {
        self.grid_set_size(c, size);
    }
    pub fn t_key(&mut self, c: &mut Ctx, vk: u16, shift: bool, ctrl: bool) -> bool {
        use crate::window::App;
        self.key(c, vk, shift, ctrl)
    }
    /// The n-th tile on screen (its picture box, window coordinates).
    pub fn t_grid_tile_rect(&self, ui: &Ui, n: usize) -> Option<crate::util::Rect> {
        self.grid.page?;
        let node = self.grid.node;
        let r = ui.n(node).rect;
        match &ui.n(node).kind {
            Kind::Grid(g) => {
                let (a, b) = g.visible(r, 0.0);
                let i = a + n + g.geo(r).cols; // a row down: surely whole on screen
                (i < b).then(|| g.tile_box(r, Some(i)))
            }
            _ => None,
        }
    }
    /// The strip's tile `off` places after the file on screen.
    pub fn t_strip_tile_rect(&self, ui: &Ui, off: usize) -> Option<crate::util::Rect> {
        let node = self.grid.strip.filter(|&n| ui.alive(n))?;
        let r = ui.n(node).rect;
        match &ui.n(node).kind {
            Kind::Grid(g) => {
                let i = g.sel? + off;
                (i < g.tiles.len()).then(|| g.tile_box(r, Some(i)))
            }
            _ => None,
        }
    }
    pub fn t_grid_node(&self) -> Option<Id> {
        self.grid.page.map(|_| self.grid.node)
    }
    pub fn t_grid_search(&mut self, c: &mut Ctx, q: &str) {
        let s = self.grid.search;
        if let Kind::TextBox(tb) = &mut c.ui.nm(s).kind {
            tb.set(q);
        }
        self.grid.query = q.into();
        self.grid.query_due = None;
        self.grid_fill(c, false);
    }
    pub fn t_grid_sort(&mut self, c: &mut Ctx, sort: u32) {
        self.s.grid_sort = sort.min(7);
        self.grid_button_texts(c.ui);
        self.grid_fill(c, false);
    }
    pub fn t_grid_names(&mut self, c: &mut Ctx, on: bool) {
        let b = self.grid.names_btn;
        let _ = self.grid_event(c, &Ev::Toggle(b, on));
    }
    pub fn t_grid_scroll(&mut self, c: &mut Ctx, to: f32, ms: f32) {
        let node = self.grid.node;
        if let Kind::Grid(g) = &mut c.ui.nm(node).kind {
            let v = to.clamp(0.0, g.scroll.max);
            if ms > 0.0 { g.scroll.to(v, ms) } else { g.scroll.offset.set(v) }
        }
        c.ui.touch(node);
    }
    pub fn t_grid_scroll_by(&mut self, c: &mut Ctx, by: f32, ms: f32) {
        let node = self.grid.node;
        if let Kind::Grid(g) = &mut c.ui.nm(node).kind {
            let v = (g.scroll.max + by).clamp(0.0, g.scroll.max);
            g.scroll.to(v, ms);
        }
        c.ui.touch(node);
    }
    pub fn t_grid_count(&self, ui: &Ui) -> String {
        if self.grid.page.is_none() {
            return String::new();
        }
        match &ui.n(self.grid.count).kind {
            Kind::Label { text, .. } => text.clone(),
            _ => String::new(),
        }
    }
    pub fn t_strip(&self, ui: &Ui) -> String {
        let Some(node) = self.grid.strip.filter(|&n| ui.alive(n)) else { return "no strip".into() };
        let r = ui.n(node).rect;
        match &ui.n(node).kind {
            Kind::Grid(g) => {
                let (a, b) = g.visible(r, 0.0);
                format!("{} tiles, on screen {}..{}, marked {:?}, thumbnails {} (asked {}), band {:.0}x{:.0} at y {:.0}", g.tiles.len(), a, b, g.sel, g.tiles.iter().filter(|t| t.thumb != 0).count(), self.grid.strip_asked.len(), r.w, r.h, r.y)
            }
            _ => "no strip".into(),
        }
    }
}
