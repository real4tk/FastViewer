// The edit mode over the live picture (phase 4a; modelled on a game's HUD editor).
//   - Every bar shows with a frame. A floating bar (pill) is dragged to where you want it by ANY part of it, its
//     buttons included. While it is dragged a faint grid shows and the bar snaps: to guides first (the window's edge
//     lines and centre lines, the other bars' edges and centres; a guide line shows the snap), else to the grid
//     (every 12 DIPs, counted from the window edge the bar is nearer to, as its place is saved); Shift = no snapping.
//   - A right-click on a bar opens that bar's menu (its buttons, hide it, reset it); on one of its buttons the
//     button's rows come first (move left / right, remove). "Buttons..." opens a small panel beside the bar: every
//     button the bar can have with a switch and up / down, so buttons are added, removed and reordered right there.
//     A right-click beside the bars: show / hide any bar, undo, redo, reset everything.
//   - Ctrl+Z / Ctrl+Y (Ctrl+Shift+Z) undo and redo every change made here; Esc leaves (it first closes the panel).
//   - The mode's own card is a small pill (undo, redo, the bars' menu, reset, Done) that can be dragged anywhere and
//     folded to a bare "Done"; its place and state are remembered (settings lines editCard / editCardSmall).
//   - While the mode is on nothing drags the window (the name pill and the top bars are bars like the others).
// Pills never overlap each other (or the bar that holds the title) and never leave the window: `settle` while
// dragging, `fit_placed` after every rebuild and resize (a pill whose saved place has no free room in this window
// is shown where the look has it). What it changes are the settings lines Settings > Buttons writes
// (viewer_baredit.rs).
use super::baredit::{At, fixed, item_icon, item_name, listable, movable, pill_name};
use super::bars::{Item, PillKind};
use super::*;
use crate::util::Rect;

/// Snap distance to a guide (DIPs) and the gap kept between two pills.
const SNAP: f32 = 7.0;
const GAP: f32 = 6.0;
/// The margin pills snap to at the window's edges.
const EDGE: f32 = 12.0;
/// The grid a dragged bar snaps to when no guide is near (its lines are drawn every 24: `Fill::EditGrid`).
const GRID: f32 = 12.0;
/// How long a bar takes to glide to the next snap place under the pointer (ms): steps of 12 look smooth, not jumpy.
const GLIDE: f32 = 70.0;

// menu rows (Ev::Menu numbers; the bars' rows carry the bar's place in `bar_model`)
const E_UNDO: u32 = 9100;
const E_REDO: u32 = 9101;
const E_RESET_ALL: u32 = 9102;
const E_DONE: u32 = 9103;
const E_HIDE: u32 = 9104;
const E_RESET_BAR: u32 = 9105;
const E_BUTTONS: u32 = 9106;
const E_LEFT: u32 = 9107;
const E_RIGHT: u32 = 9108;
const E_REMOVE: u32 = 9109;
const E_BAR_SHOW: u32 = 9150;
const E_BAR_PANEL: u32 = 9200;
const E_END: u32 = 9250;

/// This look's bar lines as they were at one moment: (key without the look's prefix, value).
type Snap = Vec<(String, String)>;

enum Drag {
    /// A pill: where in it the pointer holds it, where it started, where it is now.
    Pill { idx: usize, grab: (f32, f32), base: Rect, now: Rect, moved: bool },
    /// The mode's own card.
    Card { grab: (f32, f32), base: Rect, now: Rect, moved: bool },
}

/// The panel with one bar's buttons.
struct Panel {
    node: Id,
    close: Id,
    scroll: Id,
    /// (button, up, down, switch)
    rows: Vec<(Item, Id, Id, Id)>,
}

pub struct EditMode {
    /// Everything the mode added to the window (removed when it ends or is rebuilt).
    nodes: Vec<Id>,
    frames: Vec<(usize, Id)>,
    /// The grid and the two guide lines (upright, level) shown while a bar is dragged.
    grid: Id,
    guides: Id,
    /// A bar was just dropped: the next rebuild lets the grid fade away and the card come back.
    dropped: bool,
    card: Id,
    done: Id,
    undo_btn: Id,
    redo_btn: Id,
    menu_btn: Id,
    reset_btn: Id,
    fold: Id,
    drag: Option<Drag>,
    /// The bar whose buttons panel is open, and the panel.
    panel_for: Option<&'static str>,
    panel: Option<Panel>,
    /// What the open right-click menu is about: the bar, and the button if it was opened on one.
    menu_for: Option<(&'static str, Option<Item>)>,
}

/// Undo and redo of the edit mode, kept while the app runs (leaving and coming back keeps them) as long as the
/// bars were not changed elsewhere in between (Settings > Buttons).
#[derive(Default)]
pub struct EditHistory {
    look: String,
    undo: Vec<Snap>,
    redo: Vec<Snap>,
    /// The lines when the mode was last left.
    left: Option<Snap>,
}

impl Viewer {
    pub(super) fn editing(&self) -> bool {
        self.edit.is_some()
    }

    /// Enters the edit mode (Settings > Buttons > "Edit on the picture").
    pub(super) fn edit_start(&mut self, c: &mut Ctx) {
        if self.edit.is_some() || self.vid.mini || self.welcome.is_some() || self.cur.is_none() {
            if self.vid.mini || self.cur.is_none() {
                c.ui.toast(fvlang::t("edit.needWindow"), I_INFO);
            }
            return;
        }
        if self.grid_open() {
            self.close_grid(c);
        }
        if self.settings_page.is_some() {
            self.close_settings(c.ui);
        }
        if self.slide.is_some() {
            self.toggle_slideshow(c);
        }
        self.pops_close(c.ui);
        self.toggle_info(c.ui, false);
        c.ui.close_menu();
        self.show_bars(c.ui, true);
        // the history goes on where it was, unless this is another look or the bars were changed elsewhere
        let t = c.ui.theme.clone();
        let now = self.edit_snapshot(&t);
        let key = bars::look_key(&t).to_string();
        if self.edit_hist.look != key || self.edit_hist.left.as_ref() != Some(&now) {
            self.edit_hist = EditHistory { look: key, ..Default::default() };
        }
        self.edit = Some(EditMode {
            nodes: Vec::new(),
            frames: Vec::new(),
            grid: 0,
            guides: 0,
            dropped: false,
            card: 0,
            done: 0,
            undo_btn: 0,
            redo_btn: 0,
            menu_btn: 0,
            reset_btn: 0,
            fold: 0,
            drag: None,
            panel_for: None,
            panel: None,
            menu_for: None,
        });
        // nothing drags the window while arranging: the name pill and the top bars are bars like the others
        c.ui.no_caption = true;
        c.ui.toasts_through = true;
        self.edit_build(c.ui);
        c.ui.toast(fvlang::t("edit.hint"), I_INFO);
    }

    pub(super) fn edit_end(&mut self, c: &mut Ctx) {
        let Some(e) = self.edit.take() else { return };
        c.ui.no_caption = false;
        c.ui.toasts_through = false;
        c.ui.toasts_low = false;
        c.ui.edit_guides = (None, None, Vec::new());
        c.ui.close_menu();
        // (left while a bar was held: it goes back to where it was)
        if let Some(Drag::Pill { idx, .. }) = &e.drag {
            if let Some(p) = self.ch.pills.get(*idx).filter(|p| c.ui.alive(p.root)) {
                c.ui.layer(p.root).dx.set(0.0);
                c.ui.layer(p.root).dy.set(0.0);
            }
        }
        for n in e.nodes {
            if c.ui.alive(n) {
                c.ui.remove(n);
            }
        }
        let t = c.ui.theme.clone();
        self.edit_hist.left = Some(self.edit_snapshot(&t));
        self.last_activity = anim::now();
        c.ui.base_dirty = true;
    }

    // ------------------------------------------------------------------ undo / redo
    fn edit_prefix(t: &Theme) -> String {
        format!("bar.{}.", bars::look_key(t))
    }

    fn edit_snapshot(&self, t: &Theme) -> Snap {
        let prefix = Self::edit_prefix(t);
        let mut v: Snap = self.s.lines_with_prefix(&prefix).map(|(k, v)| (k.to_string(), v.to_string())).collect();
        // (1.x's hide= is part of what Reset changes, so undo brings it back too)
        if let Some(h) = self.s.line("hide") {
            v.push(("\u{1}hide".to_string(), h.to_string()));
        }
        v.sort();
        v
    }

    fn edit_restore(&mut self, t: &Theme, snap: &Snap) {
        let prefix = Self::edit_prefix(t);
        self.s.remove_prefix(&prefix);
        self.s.remove_line("hide");
        for (k, v) in snap {
            if k == "\u{1}hide" {
                self.s.set_line("hide", v);
            } else {
                self.s.set_line(&format!("{prefix}{k}"), v);
            }
        }
        self.save();
    }

    /// One change to the bars, as one undo step (nothing is kept if it changed nothing), then everything is rebuilt.
    fn edit_change(&mut self, c: &mut Ctx, f: impl FnOnce(&mut Viewer, &Theme)) {
        let t = c.ui.theme.clone();
        let before = self.edit_snapshot(&t);
        f(self, &t);
        if self.edit_snapshot(&t) != before {
            self.edit_hist.undo.push(before);
            if self.edit_hist.undo.len() > 300 {
                self.edit_hist.undo.remove(0);
            }
            self.edit_hist.redo.clear();
        }
        self.edit_refresh(c);
    }

    pub(super) fn edit_undo(&mut self, c: &mut Ctx) {
        let t = c.ui.theme.clone();
        let Some(prev) = self.edit_hist.undo.pop() else { return };
        self.edit_hist.redo.push(self.edit_snapshot(&t));
        self.edit_restore(&t, &prev);
        self.edit_refresh(c);
    }

    pub(super) fn edit_redo(&mut self, c: &mut Ctx) {
        let t = c.ui.theme.clone();
        let Some(next) = self.edit_hist.redo.pop() else { return };
        self.edit_hist.undo.push(self.edit_snapshot(&t));
        self.edit_restore(&t, &next);
        self.edit_refresh(c);
    }

    /// Keys while arranging; everything is the mode's (nothing reaches the file behind it).
    pub(super) fn edit_key(&mut self, c: &mut Ctx, vk: u16, shift: bool, ctrl: bool) {
        let k = VIRTUAL_KEY(vk);
        if k == VK_ESCAPE {
            if c.ui.open_menu.is_some() {
                c.ui.close_menu();
            } else if self.edit.as_ref().map(|e| e.panel_for.is_some()).unwrap_or(false) {
                self.edit_panel(c, None);
            } else {
                self.edit_end(c);
            }
        } else if ctrl && vk == b'Z' as u16 {
            if shift { self.edit_redo(c) } else { self.edit_undo(c) }
        } else if ctrl && vk == b'Y' as u16 {
            self.edit_redo(c);
        }
    }

    // ------------------------------------------------------------------ building
    /// The bars were made again for another kind of file while arranging: a drag ends (its bar is gone) and the frames
    /// go around the new bars (code review, 21 Dec 2026: the old numbers were past the end, which closed the app).
    pub(super) fn edit_new_bars(&mut self, ui: &mut Ui) {
        if util::flag("--edit-bars-old") {
            return;
        }
        if let Some(e) = self.edit.as_mut() {
            e.drag = None;
            // (another window picked another look: Undo here put this look's bars into that one: second code review, P6)
            let key = bars::look_key(&ui.theme).to_string();
            if self.edit_hist.look != key {
                self.edit_hist = EditHistory { look: key, ..Default::default() };
            }
            self.edit_build(ui);
        }
    }

    /// Builds (or rebuilds) the mode's own layer: the veil, the grid and guides, a frame around every bar, the card,
    /// and the buttons panel if one is open.
    pub(super) fn edit_build(&mut self, ui: &mut Ui) {
        let Some(old) = self.edit.as_mut() else { return };
        // (the panel's list stays where it was scrolled to)
        let scrolled = old.panel.as_ref().filter(|p| ui.alive(p.scroll)).map(|p| match &ui.n(p.scroll).kind {
            Kind::Scroll(s) => s.offset.target(),
            _ => 0.0,
        });
        for n in std::mem::take(&mut old.nodes) {
            if ui.alive(n) {
                ui.remove(n);
            }
        }
        old.panel = None;
        let dropped = std::mem::take(&mut old.dropped);
        let panel_for = old.panel_for;
        // the "2x" pill shows all through the mode: shown before the frames are made, or it gets none (round 3)
        self.sync_hold_pill(ui);
        ui.layout();
        let root = ui.root;
        let mo = ui.theme.motion.clone();
        let t = ui.theme.clone();
        let mut nodes = Vec::new();
        let mut frames = Vec::new();
        // a light veil so the frames stand out; the picture stays clearly visible
        let veil = ui.add(root, Kind::Panel { fill: Fill::EditVeil, radius: 0.0, edge: false, shadow: false }, Style::leaf().abs_edges(Align::Stretch, Align::Stretch, 0.0, 0.0, 0.0, 0.0));
        ui.make_layer(veil, 0.0);
        // the grid a dragged bar snaps to: shown only while a bar is dragged (after a drop it fades away)
        let grid = ui.add(root, Kind::Panel { fill: Fill::EditGrid, radius: 0.0, edge: false, shadow: false }, Style::leaf().abs_edges(Align::Stretch, Align::Stretch, 0.0, 0.0, 0.0, 0.0));
        ui.make_layer(grid, 0.0);
        if dropped {
            ui.layer(grid).opacity.set(1.0);
            ui.layer(grid).opacity.to_comp(0.0, mo.ms(260.0), Curve::Out3);
        } else {
            ui.layer(grid).opacity.set(0.0);
        }
        // the guide lines of a snap (`Ui::edit_guides`): one layer over the whole window, drawn while a bar is dragged
        let guides = ui.add(root, Kind::Panel { fill: Fill::EditGuide, radius: 0.0, edge: false, shadow: false }, Style::leaf().abs_edges(Align::Stretch, Align::Stretch, 0.0, 0.0, 0.0, 0.0));
        ui.make_layer(guides, 0.0);
        ui.edit_guides = (None, None, Vec::new());
        // all of these under the bars: the veil dims the picture, not the bars being arranged, and a guide line
        // runs behind the bars instead of striking through their text
        {
            let mine = [veil, grid, guides];
            let kids = &mut ui.nm(root).children;
            kids.retain(|k| !mine.contains(k));
            let first_bar = self.ch.roots.iter().filter_map(|r| kids.iter().position(|k| k == r)).min().unwrap_or(kids.len());
            for (n, k) in mine.into_iter().enumerate() {
                kids.insert(first_bar + n, k);
            }
        }
        nodes.extend([veil, grid, guides]);
        for (i, p) in self.ch.pills.iter().enumerate() {
            if !ui.alive(p.root) || !ui.n(p.root).shown || p.kind == PillKind::Mini {
                continue;
            }
            let r = Self::pill_box(ui, p);
            let rad = match &ui.n(p.root).kind {
                Kind::Panel { radius, .. } => *radius,
                _ => 8.0,
            };
            let fr = Rect::new(r.x - 4.0, r.y - 4.0, r.w + 8.0, r.h + 8.0).intersect(&Rect::new(3.0, 3.0, ui.w - 6.0, ui.h - 6.0));
            let f = ui.add(root, Kind::Panel { fill: Fill::EditFrame(movable(p.kind)), radius: (rad + 4.0).min(r.h / 2.0 + 4.0), edge: false, shadow: false }, Style::leaf().w(Size::Px(fr.w.max(8.0))).h(Size::Px(fr.h.max(8.0))).abs(Align::Start, Align::Start, fr.x, fr.y));
            ui.set_name(f, &format!("{}{}", pill_name(p.id, p.kind), if movable(p.kind) { fvlang::t("edit.dragTip") } else { fvlang::t("edit.rightTip") }), "");
            ui.make_layer(f, 4.0);
            nodes.push(f);
            frames.push((i, f));
        }
        // ---- the card: a small pill that can be dragged anywhere and folded to a bare "Done"
        let small = self.s.line("editCardSmall") == Some("1");
        let card = ui.add(root, Kind::Panel { fill: Fill::Flyout, radius: 23.0, edge: true, shadow: true }, Style::row().h(Size::Px(46.0)).pad(8.0, 0.0, 8.0, 0.0).gap(2.0).align(Align::Center).abs(Align::Center, Align::Start, 0.0, 0.0));
        ui.set_name(card, fvlang::t("edit.title"), fvlang::t("edit.dragCard"));
        ui.make_layer(card, 30.0);
        if dropped {
            ui.layer(card).opacity.set(0.0);
            ui.layer(card).opacity.to_comp(1.0, mo.ms(200.0), Curve::Out3);
        }
        nodes.push(card);
        let grip = ui.add(card, Kind::Panel { fill: Fill::EditGrip, radius: 0.0, edge: false, shadow: false }, Style::leaf().w(Size::Px(18.0)).h(Size::Px(30.0)));
        ui.set_name(grip, fvlang::t("edit.moveCard"), fvlang::t("edit.dragCard"));
        let icon_btn = |ui: &mut Ui, g: char, name: &str, tip: &str| -> Id {
            let b = ui.add(card, Kind::Button { label: String::new(), icon: Some(g), look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(34.0)).h(Size::Px(34.0)));
            ui.set_name(b, name, tip);
            b
        };
        let (mut undo_btn, mut redo_btn, mut menu_btn, mut reset_btn) = (0, 0, 0, 0);
        if !small {
            undo_btn = icon_btn(ui, '\u{E7A7}', fvlang::t("edit.undo"), fvlang::t("custom.undoTip"));
            redo_btn = icon_btn(ui, '\u{E7A6}', fvlang::t("edit.redo"), fvlang::t("custom.redoTip"));
            menu_btn = icon_btn(ui, I_MORE, fvlang::t("edit.barsAndButtons"), fvlang::t("edit.barsAndButtonsTip"));
            reset_btn = icon_btn(ui, '\u{E72C}', fvlang::t("edit.resetDesign"), fvlang::t("edit.resetDesignTip"));
            ui.nm(undo_btn).enabled = !self.edit_hist.undo.is_empty();
            ui.nm(redo_btn).enabled = !self.edit_hist.redo.is_empty();
            ui.nm(reset_btn).enabled = self.bar_changed(&t);
        }
        let done = ui.add(card, Kind::Button { label: fvlang::t("btn.done").into(), icon: None, look: BtnLook::Accent, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(72.0)).h(Size::Px(32.0)));
        ui.set_name(done, fvlang::t("btn.done"), fvlang::t("edit.leaveTip"));
        let fold = icon_btn(ui, if small { '\u{E70D}' } else { '\u{E70E}' }, if small { fvlang::t("edit.showButtons") } else { fvlang::t("edit.fold") }, if small { fvlang::t("edit.unfoldTip") } else { fvlang::t("edit.foldTip") });
        // ---- the panel with one bar's buttons
        let mut panel: Option<Panel> = None;
        if let Some(pid) = panel_for {
            let model = self.bar_model(&t);
            if let Some(pe) = model.iter().find(|p| p.id == pid) {
                // (2.0.0 final check: as wide as its longest name needs, up to the window: 'File details (type, size,
                // dimensions)' was cut in a 310 wide panel in every window. `--buttons-word-old` = before)
                let st = ui.theme.body;
                let longest = pe.rows.iter().map(|(it, _)| ui.text.layout(item_name(*it), st, f32::INFINITY).w).fold(0.0f32, f32::max);
                let want = if util::flag("--buttons-word-old") { 310.0 } else { (longest.ceil() + 190.0).max(310.0) };
                let pw = want.min(ui.w - 16.0).max(200.0);
                let row_h = 36.0;
                // as tall as its rows, or what fits between the top and the bottom bars; then half a row shows at the
                // end: there is more to scroll to
                let room = (ui.h - (ui.menu_top + 10.0).max(60.0) - 100.0).max(row_h * 2.5);
                let list_h = if pe.rows.len() as f32 * row_h <= room { pe.rows.len() as f32 * row_h } else { ((room / row_h).floor() - 0.5).max(2.0) * row_h };
                let node = ui.add(root, Kind::Panel { fill: Fill::Flyout, radius: t.r_menu.max(8.0), edge: true, shadow: true }, Style::col().w(Size::Px(pw)).pad_all(10.0).gap(4.0).abs(Align::Start, Align::Start, 0.0, 0.0));
                ui.set_name(node, &fvlang::tf("edit.barButtons", &[("bar", &pe.name.to_string())]), "");
                ui.make_layer(node, 30.0);
                // (it covers the bars under it, also in a see-through look: an arrow showed through its rows)
                ui.nm(node).hole = t.r_menu.max(8.0);
                // on clear glass: a shade behind the rows (switches that are off and greyed arrows sank into a bright
                // picture)
                if t.glass == crate::theme::Glass::Clear {
                    ui.add(node, Kind::Panel { fill: Fill::EditVeil, radius: t.r_menu.max(8.0), edge: false, shadow: false }, Style::leaf().abs_edges(Align::Stretch, Align::Stretch, -10.0, -10.0, -10.0, -10.0));
                }
                nodes.push(node);
                let head = ui.add(node, Kind::Spacer, Style::row().w(Size::Fill(1.0)).gap(6.0).align(Align::Center).pad(4.0, 0.0, 0.0, 0.0));
                ui.add(head, Kind::Label { text: pe.name.into(), role: TextRole::Strong, wrap: false }, Style::leaf().w(Size::Fill(1.0)));
                let close = ui.add(head, Kind::Button { label: String::new(), icon: Some('\u{E711}'), look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(30.0)).h(Size::Px(30.0)));
                ui.set_name(close, fvlang::t("btn.close"), fvlang::t("btn.closeEsc"));
                if !pe.on {
                    ui.add(node, Kind::Label { text: fvlang::t("edit.barHidden").into(), role: TextRole::Secondary, wrap: true }, Style::leaf().w(Size::Fill(1.0)).pad(4.0, 0.0, 4.0, 4.0));
                }
                let scroll = ui.add(node, Kind::Scroll(Scroller::new()), Style::col().w(Size::Fill(1.0)).h(Size::Px(list_h)));
                if let (Some(off), Kind::Scroll(s)) = (scrolled, &mut ui.nm(scroll).kind) {
                    s.offset.set(off.max(0.0));
                }
                let n_on = pe.rows.iter().filter(|(_, on)| *on).count();
                let mut rows = Vec::new();
                for (k, (it, on)) in pe.rows.iter().enumerate() {
                    let row = ui.add(scroll, Kind::Spacer, Style::row().w(Size::Fill(1.0)).h(Size::Px(row_h)).gap(2.0).align(Align::Center).pad(4.0, 0.0, 2.0, 0.0));
                    ui.add(row, Kind::Label { text: item_icon(*it).to_string(), role: TextRole::RowIcon, wrap: false }, Style::leaf().w(Size::Px(24.0)));
                    ui.add(row, Kind::Label { text: item_name(*it).into(), role: if *on { TextRole::Body } else { TextRole::Secondary }, wrap: false }, Style::leaf().w(Size::Fill(1.0)).pad(4.0, 0.0, 0.0, 0.0));
                    let up = ui.add(row, Kind::Button { label: String::new(), icon: Some('\u{E70E}'), look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(28.0)).h(Size::Px(28.0)));
                    ui.set_name(up, &fvlang::tf("edit.earlier", &[("item", &(item_name(*it)).to_string())]), fvlang::t("edit.earlierTip"));
                    let down = ui.add(row, Kind::Button { label: String::new(), icon: Some('\u{E70D}'), look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(28.0)).h(Size::Px(28.0)));
                    ui.set_name(down, &fvlang::tf("edit.later", &[("item", &(item_name(*it)).to_string())]), fvlang::t("edit.laterTip"));
                    // (the rows that are on come first, in the bar's order: only those move)
                    ui.nm(up).enabled = *on && k > 0;
                    ui.nm(down).enabled = *on && k + 1 < n_on;
                    // (the window's own buttons stay: they can be moved along the bar, not taken off it)
                    let sw = if fixed(*it) {
                        // (2.0.0 final check: the word in the app's language, as wide as it needs; it was English
                        // in every language, 44 wide. `--buttons-word-old` = before)
                        let old = util::flag("--buttons-word-old");
                        let word = if old { "always" } else { fvlang::t("edit.alwaysWord") };
                        let st = crate::ui::role_style(&ui.theme, TextRole::Caption2);
                        let ww = if old { 44.0 } else { (ui.text.layout(word, st, f32::INFINITY).w.ceil() + 2.0).max(44.0) };
                        let lock = ui.add(row, Kind::Label { text: word.into(), role: TextRole::Caption2, wrap: false }, Style::leaf().w(Size::Px(ww)));
                        ui.set_name(lock, &fvlang::tf("edit.always", &[("item", &(item_name(*it)).to_string())]), fvlang::t("edit.alwaysTip"));
                        0
                    } else {
                        let sw = ui.add(row, Kind::Switch { on: *on, label: String::new(), knob: Anim::new(if *on { 1.0 } else { 0.0 }) }, Style::leaf());
                        ui.set_name(sw, &fvlang::tf("edit.onBar", &[("item", &(item_name(*it)).to_string())]), "");
                        sw
                    };
                    rows.push((*it, up, down, sw));
                }
                panel = Some(Panel { node, close, scroll, rows });
            }
        }
        let e = self.edit.as_mut().unwrap();
        e.nodes = nodes;
        e.frames = frames;
        e.grid = grid;
        e.guides = guides;
        e.card = card;
        e.done = done;
        e.undo_btn = undo_btn;
        e.redo_btn = redo_btn;
        e.menu_btn = menu_btn;
        e.reset_btn = reset_btn;
        e.fold = fold;
        e.drag = None;
        if panel.is_none() {
            e.panel_for = None;
        }
        let panel_node = panel.as_ref().map(|p| p.node);
        e.panel = panel;
        ui.set_focus(Some(done));
        ui.layout();
        // ---- where the card sits: where the user left it, else the first free place under the top bars
        let cr = ui.n(card).rect;
        let boxes: Vec<Rect> = self.ch.pills.iter().filter(|p| ui.alive(p.root) && ui.n(p.root).shown && p.kind != PillKind::InkBottom && p.kind != PillKind::Mini).map(|p| Self::pill_box(ui, p)).filter(|r| r.w > 0.0 && r.h > 0.0).collect();
        let place = match self.s.line("editCard").and_then(At::parse) {
            Some(at) => {
                ui.nm(card).style.abs = Some(Abs { h: at.h, v: at.v, x: at.x, y: at.y, x2: 0.0, y2: 0.0 });
                ui.layout_dirty = true;
                ui.layout();
                let r = ui.n(card).rect;
                Rect::new(r.x.clamp(4.0, (ui.w - r.w - 4.0).max(4.0)), r.y.clamp(4.0, (ui.h - r.h - 4.0).max(4.0)), r.w, r.h)
            }
            None => {
                let x = (ui.w - cr.w) / 2.0;
                let free = |y: f32| y + cr.h <= ui.h - 4.0 && !boxes.iter().any(|b| b.x < x + cr.w + 6.0 && x - 6.0 < b.r() && b.y < y + cr.h + 6.0 && y - 6.0 < b.b());
                // (under the place the messages come up at, so the mode's own hint does not land on it)
                let top = (ui.menu_top + 62.0).max(64.0).min((ui.h - cr.h - 80.0).max(12.0));
                let y = (0..60).map(|k| top + k as f32 * 12.0).find(|&y| free(y)).unwrap_or(top);
                Rect::new(x, y, cr.w, cr.h)
            }
        };
        ui.nm(card).style.abs = Some(Abs { h: Align::Start, v: Align::Start, x: place.x.round(), y: place.y.round(), x2: 0.0, y2: 0.0 });
        // (messages come up at the top; with the card up there they come up at the bottom instead)
        ui.toasts_low = place.y < ui.menu_top + 64.0;
        // ---- the panel: under its bar, or above it, inside the window
        if let (Some(node), Some(pid)) = (panel_node, panel_for) {
            let pr = ui.n(node).rect;
            let anchor = self.ch.pills.iter().find(|p| p.id == pid && ui.alive(p.root) && ui.n(p.root).shown).map(|p| Self::pill_box(ui, p));
            let (x, y) = match anchor {
                Some(b) => {
                    let y = if b.b() + 10.0 + pr.h <= ui.h - 8.0 { b.b() + 10.0 } else if b.y - 10.0 - pr.h >= 8.0 { b.y - 10.0 - pr.h } else { (ui.h - pr.h) / 2.0 };
                    (b.cx() - pr.w / 2.0, y)
                }
                None => ((ui.w - pr.w) / 2.0, (ui.h - pr.h) / 2.0),
            };
            let mut x = x.clamp(8.0, (ui.w - pr.w - 8.0).max(8.0)).round();
            let y = y.clamp(8.0, (ui.h - pr.h - 8.0).max(8.0)).round();
            // beside the card when it would land on it and there is room (undo and Done stay in sight)
            if x < place.r() + 8.0 && place.x - 8.0 < x + pr.w && y < place.b() + 8.0 && place.y - 8.0 < y + pr.h {
                if place.x - 8.0 - pr.w >= 8.0 {
                    x = (place.x - 8.0 - pr.w).round();
                } else if place.r() + 8.0 + pr.w <= ui.w - 8.0 {
                    x = (place.r() + 8.0).round();
                }
            }
            ui.nm(node).style.abs = Some(Abs { h: Align::Start, v: Align::Start, x, y, x2: 0.0, y2: 0.0 });
        }
        ui.layout_dirty = true;
        ui.layout();
    }

    /// A pill's box on screen: its container, or for Ink's top row (a tall gradient) the row with the buttons.
    fn pill_box(ui: &Ui, p: &PillNodes) -> Rect {
        match p.kind {
            PillKind::InkTop | PillKind::InkBottom => {
                let mut r: Option<Rect> = None;
                for &pa in &p.parents {
                    let pr = ui.n(pa).rect;
                    if pr.w > 0.0 && pr.h > 0.0 && pr.h < 120.0 {
                        r = Some(r.map(|x| x.union(&pr)).unwrap_or(pr));
                    }
                }
                r.unwrap_or(ui.n(p.root).rect)
            }
            _ => ui.n(p.root).rect,
        }
    }

    fn edit_refresh(&mut self, c: &mut Ctx) {
        self.build_chrome(c.ui);
        self.show_bars_now(c.ui);
        self.edit_build(c.ui);
    }

    /// The bars at full strength at once (the edit mode: no fade while arranging).
    fn show_bars_now(&mut self, ui: &mut Ui) {
        self.bars_shown = true;
        for &id in &self.ch.fade {
            if ui.alive(id) {
                let l = ui.layer(id);
                l.opacity.set(1.0);
                l.dy.set(0.0);
            }
        }
    }

    /// Opens (Some) or closes (None) the buttons panel of a bar.
    fn edit_panel(&mut self, c: &mut Ctx, pill: Option<&'static str>) {
        if let Some(e) = self.edit.as_mut() {
            e.panel_for = pill;
        }
        self.edit_build(c.ui);
    }

    /// Does this bar hold the window's own buttons? (It can't be hidden: the window could not be closed.)
    pub(super) fn pill_holds_window(&self, t: &Theme, pill: &str) -> bool {
        [false, true].into_iter().any(|av| bars::pills(&self.s, t, av, false).into_iter().any(|p| p.id == pill && p.sections.iter().flatten().any(|(i, _)| fixed(*i))))
    }

    // ------------------------------------------------------------------ events
    /// The mode's own buttons, menus and panel; true = handled.
    pub(super) fn edit_event(&mut self, c: &mut Ctx, ev: &Ev) -> bool {
        let Some(e) = &self.edit else { return false };
        match ev {
            Ev::Click(id) if *id == e.done => {
                self.edit_end(c);
                true
            }
            Ev::Click(id) if *id == e.undo_btn && e.undo_btn != 0 => {
                self.edit_undo(c);
                true
            }
            Ev::Click(id) if *id == e.redo_btn && e.redo_btn != 0 => {
                self.edit_redo(c);
                true
            }
            Ev::Click(id) if *id == e.reset_btn && e.reset_btn != 0 => {
                self.edit_reset_all(c);
                true
            }
            Ev::Click(id) if *id == e.menu_btn && e.menu_btn != 0 => {
                let owner = e.menu_btn;
                let items = self.edit_bars_menu(c.ui, false);
                if let Some(e) = self.edit.as_mut() {
                    e.menu_for = None;
                }
                let kb = c.ui.focus_visible;
                c.ui.open_menu(owner, items, kb);
                true
            }
            Ev::Click(id) if *id == e.fold => {
                let small = self.s.line("editCardSmall") == Some("1");
                self.s.set_line("editCardSmall", if small { "0" } else { "1" });
                self.save();
                self.edit_build(c.ui);
                true
            }
            Ev::Click(id) if e.panel.as_ref().map(|p| p.close == *id).unwrap_or(false) => {
                self.edit_panel(c, None);
                true
            }
            Ev::Click(id) if e.panel.as_ref().map(|p| p.rows.iter().any(|r| r.1 == *id || r.2 == *id)).unwrap_or(false) => {
                let (pid, p) = (e.panel_for, e.panel.as_ref().unwrap());
                let (item, d) = p.rows.iter().find_map(|r| if r.1 == *id { Some((r.0, -1)) } else if r.2 == *id { Some((r.0, 1)) } else { None }).unwrap();
                if let Some(pid) = pid {
                    self.edit_change(c, |v, t| v.bar_move_item(t, pid, item, d));
                }
                true
            }
            Ev::Toggle(id, on) if *id != 0 && e.panel.as_ref().map(|p| p.rows.iter().any(|r| r.3 == *id)).unwrap_or(false) => {
                let (pid, p) = (e.panel_for, e.panel.as_ref().unwrap());
                let item = p.rows.iter().find(|r| r.3 == *id).map(|r| r.0).unwrap();
                let on = *on;
                if let Some(pid) = pid {
                    self.edit_change(c, |v, t| v.bar_set_item(t, pid, item, on, None));
                }
                true
            }
            Ev::Menu(_, item) if (E_UNDO..E_END).contains(item) => {
                self.edit_menu_pick(c, *item);
                true
            }
            Ev::Context(_, x, y) => {
                self.edit_context(c, *x, *y);
                true
            }
            // nothing else acts while arranging (a click on a bar's button is the start of a drag)
            Ev::Click(_) | Ev::Toggle(..) | Ev::Value(..) | Ev::Select(..) | Ev::Menu(..) => true,
            _ => false,
        }
    }

    fn edit_reset_all(&mut self, c: &mut Ctx) {
        self.edit_change(c, |v, t| v.bar_reset(t));
        c.ui.toast(fvlang::t("edit.resetToast"), '\u{E72C}');
    }

    /// The rows for every bar of the look: shown or hidden, and its buttons. `all` = with undo, redo, reset, Done
    /// (the right-click menu beside the bars).
    fn edit_bars_menu(&self, ui: &Ui, all: bool) -> Vec<MenuItem> {
        let t = &ui.theme;
        let model = self.bar_model(t);
        // (only what can be done is listed: greyed rows were hard to read over a picture in see-through looks.
        // A bar with the window's own buttons can't be hidden, so it has no tick row.)
        let mut items = vec![MenuItem::heading(fvlang::t("edit.bars"))];
        for (i, p) in model.iter().enumerate().take(40) {
            if !self.pill_holds_window(t, p.id) {
                items.push(MenuItem::check(E_BAR_SHOW + i as u32, p.name, p.on));
            }
        }
        items.push(MenuItem::sep());
        items.push(MenuItem::sub(Some(I_MORE), fvlang::t("edit.buttonsOfBar"), model.iter().enumerate().take(40).map(|(i, p)| MenuItem::item(E_BAR_PANEL + i as u32, None, p.name, "")).collect()));
        let (undo, redo, changed) = (!self.edit_hist.undo.is_empty(), !self.edit_hist.redo.is_empty(), self.bar_changed(t));
        if all && (undo || redo) {
            items.push(MenuItem::sep());
            if undo {
                items.push(MenuItem::item(E_UNDO, Some('\u{E7A7}'), fvlang::t("edit.undo"), "Ctrl+Z"));
            }
            if redo {
                items.push(MenuItem::item(E_REDO, Some('\u{E7A6}'), fvlang::t("edit.redo"), "Ctrl+Y"));
            }
        }
        if changed || all {
            items.push(MenuItem::sep());
        }
        if changed {
            items.push(MenuItem::item(E_RESET_ALL, Some('\u{E72C}'), fvlang::t("edit.resetAll"), ""));
        }
        if all {
            items.push(MenuItem::item(E_DONE, Some('\u{E72B}'), fvlang::t("btn.done"), "Esc"));
        }
        items
    }

    /// A right-click while arranging: the menu of the bar (and button) under the pointer, or the bars' menu.
    fn edit_context(&mut self, c: &mut Ctx, x: f32, y: f32) {
        let ui = &mut *c.ui;
        let Some(e) = self.edit.as_ref() else { return };
        if ui.n(e.card).rect.contains(x, y) || e.panel.as_ref().map(|p| ui.n(p.node).rect.contains(x, y)).unwrap_or(false) {
            return;
        }
        let t = ui.theme.clone();
        let hit = self.ch.pills.iter().find(|p| ui.alive(p.root) && ui.n(p.root).shown && p.kind != PillKind::Mini && p.kind != PillKind::InkBottom && Self::pill_box(ui, p).inset(-4.0).contains(x, y));
        let (items, target) = match hit {
            Some(p) => {
                let item = p.items.iter().find(|(id, it)| ui.alive(*id) && ui.n(*id).shown && listable(*it) && ui.n(*id).rect.contains(x, y)).map(|(_, it)| *it);
                let mut items = Vec::new();
                if let Some(it) = item {
                    let single = matches!(p.kind, PillKind::Arrow(_) | PillKind::HaloName | PillKind::Hold);
                    let order: Vec<Item> = p.items.iter().map(|(_, i)| *i).filter(|i| listable(*i)).collect();
                    let at = order.iter().position(|i| *i == it);
                    let mut rows = Vec::new();
                    if !single && at.map(|a| a > 0).unwrap_or(false) {
                        rows.push(MenuItem::item(E_LEFT, Some(I_PREV), fvlang::t("edit.moveLeft"), ""));
                    }
                    if !single && at.map(|a| a + 1 < order.len()).unwrap_or(false) {
                        rows.push(MenuItem::item(E_RIGHT, Some(I_NEXT), fvlang::t("edit.moveRight"), ""));
                    }
                    if !single && !fixed(it) {
                        rows.push(MenuItem::item(E_REMOVE, Some('\u{E738}'), fvlang::t("edit.removeFromBar"), fvlang::t("edit.staysInMore")));
                    }
                    if !rows.is_empty() {
                        items.push(MenuItem::heading(item_name(it)));
                        items.extend(rows);
                        items.push(MenuItem::sep());
                    }
                }
                items.push(MenuItem::heading(pill_name(p.id, p.kind)));
                // (2.0.0: the row was English in every language; `--buttons-word-old` = as before)
                items.push(MenuItem::item(E_BUTTONS, Some(I_MORE), if crate::util::flag("--buttons-word-old") { "Buttons..." } else { fvlang::t("edit.buttons") }, ""));
                if !self.pill_holds_window(&t, p.id) {
                    items.push(MenuItem::item(E_HIDE, Some('\u{E711}'), fvlang::t("edit.hideBar"), ""));
                }
                let key = self.bar_key(&t, p.id);
                if self.s.line(&key).is_some() || self.s.line(&format!("{key}.at")).is_some() {
                    items.push(MenuItem::item(E_RESET_BAR, Some('\u{E72C}'), fvlang::t("edit.resetBar"), ""));
                }
                (items, Some((p.id, item)))
            }
            None => (self.edit_bars_menu(ui, true), None),
        };
        if let Some(e) = self.edit.as_mut() {
            e.menu_for = target;
        }
        let owner = self.stage;
        ui.open_context(owner, x, y, items, false);
    }

    fn edit_menu_pick(&mut self, c: &mut Ctx, item: u32) {
        let target = self.edit.as_ref().and_then(|e| e.menu_for);
        match item {
            E_UNDO => self.edit_undo(c),
            E_REDO => self.edit_redo(c),
            E_RESET_ALL => self.edit_reset_all(c),
            E_DONE => self.edit_end(c),
            E_BUTTONS => {
                if let Some((pid, _)) = target {
                    self.edit_panel(c, Some(pid));
                }
            }
            E_HIDE => {
                if let Some((pid, _)) = target {
                    let t = c.ui.theme.clone();
                    if !self.pill_holds_window(&t, pid) {
                        self.edit_change(c, |v, t| v.bar_set_pill(t, pid, false));
                        c.ui.toast(fvlang::t("edit.hiddenToast"), I_INFO);
                    }
                }
            }
            E_RESET_BAR => {
                if let Some((pid, _)) = target {
                    self.edit_change(c, |v, t| {
                        let key = v.bar_key(t, pid);
                        v.s.remove_line(&key);
                        v.s.remove_line(&format!("{key}.at"));
                        v.save();
                    });
                }
            }
            E_LEFT | E_RIGHT => {
                if let Some((pid, Some(it))) = target {
                    self.edit_change(c, |v, t| v.bar_move_item(t, pid, it, if item == E_LEFT { -1 } else { 1 }));
                }
            }
            E_REMOVE => {
                if let Some((pid, Some(it))) = target {
                    if !fixed(it) {
                        self.edit_change(c, |v, t| v.bar_set_item(t, pid, it, false, None));
                    }
                }
            }
            n if (E_BAR_SHOW..E_BAR_PANEL).contains(&n) => {
                let t = c.ui.theme.clone();
                if let Some(p) = self.bar_model(&t).get((n - E_BAR_SHOW) as usize) {
                    let (pid, on) = (p.id, p.on);
                    if on && self.pill_holds_window(&t, pid) {
                        return;
                    }
                    self.edit_change(c, |v, t| v.bar_set_pill(t, pid, !on));
                }
            }
            n if (E_BAR_PANEL..E_END).contains(&n) => {
                let t = c.ui.theme.clone();
                if let Some(p) = self.bar_model(&t).get((n - E_BAR_PANEL) as usize) {
                    let pid = p.id;
                    self.edit_panel(c, Some(pid));
                }
            }
            _ => {}
        }
    }

    // ------------------------------------------------------------------ the pointer
    /// A press while arranging. false = let the UI have it (the card's and the panel's own controls, an open menu).
    pub(super) fn edit_press(&mut self, c: &mut Ctx, x: f32, y: f32) -> bool {
        let ui = &mut *c.ui;
        let Some(e) = self.edit.as_mut() else { return false };
        e.drag = None;
        if ui.open_menu.is_some() {
            return false;
        }
        // the panel: its own controls; a press beside it closes it
        if let Some(p) = e.panel.as_ref() {
            if ui.n(p.node).rect.contains(x, y) {
                return false;
            }
            e.panel_for = None;
            self.edit_build(ui);
            return true;
        }
        let hit = ui.hit(x, y);
        if ui.n(e.card).rect.contains(x, y) {
            // its buttons are buttons; anywhere else it is taken and moved
            if hit.map(|h| h != e.card && ui.interactive(h)).unwrap_or(false) {
                return false;
            }
            let r = ui.n(e.card).rect;
            e.drag = Some(Drag::Card { grab: (x - r.x, y - r.y), base: r, now: r, moved: false });
            return true;
        }
        // a bar that floats: by any part of it, its buttons too
        for (pi, p) in self.ch.pills.iter().enumerate() {
            if !ui.alive(p.root) || !ui.n(p.root).shown || !movable(p.kind) {
                continue;
            }
            let r = ui.n(p.root).rect;
            if r.contains(x, y) {
                e.drag = Some(Drag::Pill { idx: pi, grab: (x - r.x, y - r.y), base: r, now: r, moved: false });
                return true;
            }
        }
        // the window's own buttons stay buttons (minimize, maximize, close)
        if hit.map(|h| matches!(self.ch.acts.get(&h), Some(A::Min) | Some(A::Max) | Some(A::Close))).unwrap_or(false) {
            return false;
        }
        true
    }

    /// The boxes a moving pill must stay clear of: every other bar on screen.
    fn edit_obstacles(&self, ui: &Ui, moving: usize) -> Vec<Rect> {
        self.ch.pills.iter().enumerate().filter(|(i, p)| *i != moving && ui.alive(p.root) && ui.n(p.root).shown && p.kind != PillKind::InkBottom).map(|(_, p)| Self::pill_box(ui, p)).filter(|r| r.w > 0.0 && r.h > 0.0).collect()
    }

    pub(super) fn edit_move(&mut self, c: &mut Ctx, x: f32, y: f32) {
        let ui = &mut *c.ui;
        let (w, h) = (ui.w, ui.h);
        let Some(mut drag) = self.edit.as_mut().and_then(|e| e.drag.take()) else { return };
        match &mut drag {
            Drag::Pill { idx, grab, base, now, moved } => {
                let obstacles = self.edit_obstacles(ui, *idx);
                let held = Rect::new(x - grab.0, y - grab.1, base.w, base.h);
                let (grid, guides, card) = {
                    let e = self.edit.as_ref().unwrap();
                    (e.grid, e.guides, e.card)
                };
                if !*moved {
                    if (held.x - base.x).abs() + (held.y - base.y).abs() < 4.0 {
                        self.edit.as_mut().unwrap().drag = Some(drag);
                        return;
                    }
                    *moved = true;
                    // the grid shows, the card steps aside
                    let mo = ui.theme.motion.clone();
                    ui.layer(grid).opacity.to_comp(1.0, mo.ms(140.0), Curve::Out3);
                    ui.layer(card).opacity.to_comp(0.0, mo.ms(120.0), Curve::Out3);
                }
                // Shift held: no snapping (the bar follows the pointer exactly)
                let free = self.test.is_none() && unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(0x10) < 0 };
                let (snapped, gx, gy) = snap(held, &obstacles, w, h, free);
                // (`--edit-break`: the stress test's own test: without this line bars land on each other and it must say so)
                let r = if crate::util::flag("--edit-break") { snapped } else { settle(snapped, &obstacles, w, h).unwrap_or(*now) };
                // a guide line only where the bar really is on its guide (the other bars may have pushed it off)
                let gx = gx.filter(|_| (r.x - snapped.x).abs() < 0.01);
                let gy = gy.filter(|_| (r.y - snapped.y).abs() < 0.01);
                *now = r;
                let (dx, dy) = (r.x - base.x, r.y - base.y);
                let ms = if free { 0.0 } else { ui.theme.motion.ms(GLIDE) };
                // (the bars were rebuilt under the hand: another file came. The drag is over)
                let Some(root) = self.ch.pills.get(*idx).map(|p| p.root) else { return };
                let mut ids = vec![root];
                if let Some((_, f)) = self.edit.as_ref().unwrap().frames.iter().find(|(i, _)| i == idx) {
                    ids.push(*f);
                }
                for id in ids {
                    // (it glides to the next snap place: steps of the grid look smooth, and it stays under the pointer)
                    ui.layer(id).dx.to(dx, ms, Curve::Out3);
                    ui.layer(id).dy.to(dy, ms, Curve::Out3);
                }
                // the lines stop at every bar (also the one in the hand)
                let mut boxes: Vec<Rect> = obstacles.iter().map(|o| o.inset(-3.0)).collect();
                boxes.push(r.inset(-3.0));
                let lines = (gx, gy, boxes);
                if ui.edit_guides != lines {
                    ui.edit_guides = lines;
                    ui.touch(guides);
                }
            }
            Drag::Card { grab, base, now, moved } => {
                let r = Rect::new((x - grab.0).clamp(4.0, (w - base.w - 4.0).max(4.0)), (y - grab.1).clamp(4.0, (h - base.h - 4.0).max(4.0)), base.w, base.h);
                if !*moved && (r.x - base.x).abs() + (r.y - base.y).abs() < 4.0 {
                    self.edit.as_mut().unwrap().drag = Some(drag);
                    return;
                }
                *moved = true;
                *now = r;
                let card = self.edit.as_ref().unwrap().card;
                ui.layer(card).dx.set(r.x - base.x);
                ui.layer(card).dy.set(r.y - base.y);
            }
        }
        self.edit.as_mut().unwrap().drag = Some(drag);
    }

    pub(super) fn edit_release(&mut self, c: &mut Ctx) {
        let Some(drag) = self.edit.as_mut().and_then(|e| e.drag.take()) else { return };
        match drag {
            Drag::Pill { idx, now, moved: true, .. } => {
                let Some(id) = self.ch.pills.get(idx).map(|p| p.id) else { return };
                let at = At::from_rect(now, c.ui.w, c.ui.h);
                self.edit.as_mut().unwrap().dropped = true;
                self.edit_change(c, |v, t| v.bar_set_place(t, id, Some(at)));
            }
            Drag::Card { now, moved: true, .. } => {
                // where it was let go, tied to the edges it is nearest to; remembered
                let at = At::from_rect(now, c.ui.w, c.ui.h);
                self.s.set_line("editCard", &at.line());
                self.save();
                let card = self.edit.as_ref().unwrap().card;
                c.ui.layer(card).dx.set(0.0);
                c.ui.layer(card).dy.set(0.0);
                c.ui.nm(card).style.abs = Some(Abs { h: Align::Start, v: Align::Start, x: now.x.round(), y: now.y.round(), x2: 0.0, y2: 0.0 });
                c.ui.toasts_low = now.y < c.ui.menu_top + 64.0;
                c.ui.layout_dirty = true;
                c.ui.layout();
            }
            _ => {}
        }
    }

    /// The cursor while arranging: the move cross while something is held, else the arrow.
    pub(super) fn edit_cursor(&self) -> u8 {
        match self.edit.as_ref().and_then(|e| e.drag.as_ref()) {
            Some(Drag::Pill { moved: true, .. }) | Some(Drag::Card { moved: true, .. }) => 2,
            _ => 1,
        }
    }

    /// After a resize (or a rebuild): pills the user placed stay inside the window and clear of every other bar.
    /// A placed pill with no free room in this window (a small window, a place another bar took) is shown where the
    /// look has it; its saved place is not changed, a bigger window puts it back.
    pub(super) fn fit_placed(&mut self, ui: &mut Ui) {
        let t = ui.theme.clone();
        let placed: Vec<usize> = self.ch.pills.iter().enumerate().filter(|(_, p)| movable(p.kind) && self.bar_place(&t, p.id).is_some() && ui.alive(p.root) && ui.n(p.root).shown).map(|(i, _)| i).collect();
        if placed.is_empty() || crate::util::flag("--edit-break") {
            return;
        }
        let (w, h) = (ui.w, ui.h);
        // the pills shown at the look's own place this time
        let mut home: Vec<usize> = Vec::new();
        for _round in 0..=placed.len() {
            // everything where it is meant to be
            for &i in &placed {
                let root = self.ch.pills[i].root;
                let abs = if home.contains(&i) {
                    self.ch.pills[i].home
                } else {
                    self.bar_place(&t, self.ch.pills[i].id).map(|at| Abs { h: at.h, v: at.v, x: at.x, y: at.y, x2: 0.0, y2: 0.0 })
                };
                ui.nm(root).style.abs = abs;
            }
            ui.layout_dirty = true;
            ui.layout();
            let mut gave_up = None;
            for &i in &placed {
                if home.contains(&i) {
                    continue;
                }
                let root = self.ch.pills[i].root;
                let r = ui.n(root).rect;
                let obstacles = self.edit_obstacles(ui, i);
                match free_spot(r, &obstacles, w, h) {
                    Some(ok) => {
                        if (ok.x - r.x).abs() > 0.5 || (ok.y - r.y).abs() > 0.5 {
                            ui.nm(root).style.abs = Some(Abs { h: Align::Start, v: Align::Start, x: ok.x, y: ok.y, x2: 0.0, y2: 0.0 });
                            ui.layout_dirty = true;
                            ui.layout();
                        }
                    }
                    None => {
                        gave_up = Some(i);
                        break;
                    }
                }
            }
            match gave_up {
                Some(i) => home.push(i),
                None => break,
            }
        }
    }

    // ------------------------------------------------------------------ tests
    pub fn t_edit(&self, ui: &Ui) -> String {
        let Some(e) = &self.edit else { return "off".into() };
        let frames: Vec<String> = e.frames.iter().map(|(i, _)| self.ch.pills.get(*i).map(|p| p.id).unwrap_or("?").to_string()).collect();
        let cr = ui.n(e.card).rect;
        format!("frames [{}]; card at {:.0},{:.0} {:.0}x{:.0}{}; undo {} redo {}; panel {}", frames.join(", "), cr.x, cr.y, cr.w, cr.h, if self.s.line("editCardSmall") == Some("1") { " folded" } else { "" }, self.edit_hist.undo.len(), self.edit_hist.redo.len(), e.panel_for.unwrap_or("none"))
    }
    /// The grid's opacity (where it is heading) and the guide lines on screen: the upright one's x, the level one's y.
    pub fn t_edit_guides(&self, ui: &mut Ui) -> (f32, Option<f32>, Option<f32>) {
        let Some(e) = &self.edit else { return (0.0, None, None) };
        let grid = e.grid;
        (ui.layer(grid).opacity.target(), ui.edit_guides.0, ui.edit_guides.1)
    }
    /// Where the bar being dragged is now (its snapped place).
    pub fn t_edit_held(&self) -> Option<Rect> {
        match self.edit.as_ref()?.drag.as_ref()? {
            Drag::Pill { now, moved: true, .. } => Some(*now),
            _ => None,
        }
    }
    pub fn t_edit_card(&self, ui: &Ui) -> Option<Rect> {
        self.edit.as_ref().map(|e| ui.n(e.card).rect)
    }
    /// The card's grip (the part it is dragged by) and its named buttons.
    pub fn t_edit_card_part(&self, ui: &Ui, what: &str) -> Option<Rect> {
        let e = self.edit.as_ref()?;
        let id = match what {
            "done" => e.done,
            "undo" => e.undo_btn,
            "redo" => e.redo_btn,
            "menu" => e.menu_btn,
            "reset" => e.reset_btn,
            "fold" => e.fold,
            _ => {
                let r = ui.n(e.card).rect;
                return Some(Rect::new(r.x + 8.0, r.y + 8.0, 18.0, 30.0));
            }
        };
        if id == 0 || !ui.alive(id) { None } else { Some(ui.n(id).rect) }
    }
    pub fn t_edit_panel(&self, ui: &Ui) -> Option<(Rect, Vec<(String, bool)>)> {
        let p = self.edit.as_ref()?.panel.as_ref()?;
        let rows = p.rows.iter().map(|(it, _, _, sw)| (item_name(*it).to_string(), *sw == 0 || matches!(&ui.n(*sw).kind, Kind::Switch { on: true, .. }))).collect();
        Some((ui.n(p.node).rect, rows))
    }
    /// The panel's controls for a button: 0 = up, 1 = down, 2 = the switch.
    pub fn t_edit_panel_ctl(&self, name: &str, which: u8) -> Option<Id> {
        let p = self.edit.as_ref()?.panel.as_ref()?;
        p.rows
            .iter()
            .find(|r| item_name(r.0) == name)
            .map(|r| match which {
                0 => r.1,
                1 => r.2,
                _ => r.3,
            })
            .filter(|id| *id != 0)
    }
    /// A right-click at a point, as the mouse does it; the open menu's rows as text.
    pub fn t_edit_context(&mut self, c: &mut Ctx, x: f32, y: f32) -> String {
        c.ui.context(Some((x, y)));
        let evs: Vec<Ev> = std::mem::take(&mut c.ui.events);
        for ev in &evs {
            self.edit_event(c, ev);
        }
        self.t_open_menu_text(c.ui)
    }
    pub fn t_open_menu_text(&self, ui: &Ui) -> String {
        let Some(m) = ui.open_menu else { return "no menu".into() };
        fn rows(items: &[MenuItem]) -> String {
            items
                .iter()
                .map(|i| match &i.kind {
                    ItemKind::Separator => "|".to_string(),
                    ItemKind::Heading => format!("[{}]", i.label),
                    ItemKind::Check(on) => format!("{} [{}]{}", i.label, if *on { "x" } else { " " }, if i.enabled { "" } else { " (off)" }),
                    ItemKind::Sub(s) => format!("{} > ({})", i.label, rows(s)),
                    _ => format!("{}{}", i.label, if i.enabled { "" } else { " (off)" }),
                })
                .collect::<Vec<_>>()
                .join(", ")
        }
        match &ui.n(m).kind {
            Kind::Menu { items, .. } => rows(items),
            _ => "no menu".into(),
        }
    }
    /// Picks a row of the open menu (or of one of its side menus) by its text; false if there is none or it is off.
    pub fn t_edit_pick(&mut self, c: &mut Ctx, label: &str) -> bool {
        let Some(m) = c.ui.open_menu else { return false };
        fn find(items: &[MenuItem], label: &str) -> Option<(u32, bool)> {
            for i in items {
                match &i.kind {
                    ItemKind::Sub(s) => {
                        if let Some(f) = find(s, label) {
                            return Some(f);
                        }
                    }
                    ItemKind::Separator | ItemKind::Heading => {}
                    _ if i.label == label => return Some((i.id, i.enabled)),
                    _ => {}
                }
            }
            None
        }
        let got = match &c.ui.n(m).kind {
            Kind::Menu { items, .. } => find(items, label),
            _ => None,
        };
        c.ui.close_menu();
        c.ui.events.clear();
        match got {
            Some((id, true)) => {
                self.edit_menu_pick(c, id);
                true
            }
            _ => false,
        }
    }
    /// The enabled rows of the open menu and its side menus (what a click can pick).
    pub fn t_open_menu_rows(&self, ui: &Ui) -> Vec<String> {
        let Some(m) = ui.open_menu else { return Vec::new() };
        fn rows(items: &[MenuItem], out: &mut Vec<String>) {
            for i in items {
                match &i.kind {
                    ItemKind::Sub(s) => rows(s, out),
                    ItemKind::Separator | ItemKind::Heading => {}
                    _ if i.enabled => out.push(i.label.clone()),
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        if let Kind::Menu { items, .. } = &ui.n(m).kind {
            rows(items, &mut out);
        }
        out
    }
    /// A bar's name as the menus show it.
    pub fn t_pill_label(&self, ui: &Ui, id: &str) -> String {
        self.bar_model(&ui.theme).iter().find(|p| p.id == id).map(|p| p.name.to_string()).unwrap_or_default()
    }
    pub fn t_mini(&self) -> bool {
        self.vid.mini
    }
    pub fn t_fullscreen(&self) -> bool {
        self.fullscreen
    }
    /// Bars that should be on screen for this file (switched on, with a button to show) but were not built: lost.
    pub fn t_bars_lost(&self, ui: &Ui) -> Vec<String> {
        if self.vid.mini {
            return Vec::new();
        }
        bars::pills(&self.s, &ui.theme, self.is_av(), false)
            .into_iter()
            .filter(|p| p.on && p.sections.iter().flatten().any(|(i, _)| listable(*i)))
            .filter(|p| !self.ch.pills.iter().any(|q| q.id == p.id && ui.alive(q.root)))
            .map(|p| p.id.to_string())
            .collect()
    }
    pub fn t_edit_rebuild(&mut self, c: &mut Ctx) {
        self.edit_build(c.ui);
    }
    pub fn t_edit_key_undo(&mut self, c: &mut Ctx) {
        self.edit_undo(c);
    }
    pub fn t_edit_start(&mut self, c: &mut Ctx) {
        self.edit_start(c);
    }
    pub fn t_edit_end(&mut self, c: &mut Ctx) {
        self.edit_end(c);
    }
    /// A pill's box on screen now (by its id).
    pub fn t_pill_rect(&self, ui: &Ui, pill: &str) -> Option<Rect> {
        self.ch.pills.iter().find(|p| p.id == pill && ui.alive(p.root) && ui.n(p.root).shown).map(|p| Self::pill_box(ui, p))
    }
    /// Every bar on screen: (id, box, can it be moved).
    pub fn t_pills(&self, ui: &Ui) -> Vec<(&'static str, Rect, bool)> {
        self.ch.pills.iter().filter(|p| ui.alive(p.root) && ui.n(p.root).shown && p.kind != PillKind::InkBottom && p.kind != PillKind::Mini).map(|p| (p.id, Self::pill_box(ui, p), movable(p.kind))).collect()
    }
    /// A button's box on screen (by its name).
    pub fn t_button_rect(&self, ui: &Ui, name: &str) -> Option<Rect> {
        for p in &self.ch.pills {
            for (id, _) in &p.items {
                if ui.alive(*id) && ui.n(*id).shown && ui.n(*id).name == name {
                    return Some(ui.n(*id).rect);
                }
            }
        }
        None
    }
    /// A whole drag as the mouse would do it: press at `from`, move through `to` in steps, let go.
    pub fn t_drag(&mut self, c: &mut Ctx, from: (f32, f32), to: (f32, f32)) {
        use crate::window::App;
        if !self.drag_begin(c, from.0, from.1, 1) {
            return;
        }
        for k in 1..=12 {
            let f = k as f32 / 12.0;
            self.drag_move(c, from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f);
        }
        self.drag_end(c, to.0, to.1);
    }
    /// A press at `from` and a move to `to`, the button kept down (then `t_drag_on`, `t_drag_drop`).
    pub fn t_drag_hold(&mut self, c: &mut Ctx, from: (f32, f32), to: (f32, f32)) {
        use crate::window::App;
        if self.drag_begin(c, from.0, from.1, 1) {
            self.t_drag_on(c, from, to);
        }
    }
    pub fn t_drag_on(&mut self, c: &mut Ctx, from: (f32, f32), to: (f32, f32)) {
        use crate::window::App;
        for k in 1..=12 {
            let f = k as f32 / 12.0;
            self.drag_move(c, from.0 + (to.0 - from.0) * f, from.1 + (to.1 - from.1) * f);
        }
    }
    pub fn t_drag_drop(&mut self, c: &mut Ctx, at: (f32, f32)) {
        use crate::window::App;
        self.drag_end(c, at.0, at.1);
    }
    /// The audit: a bar held in mid-drag at the window's middle, so the grid and both guide lines show.
    pub fn t_edit_drag_demo(&mut self, c: &mut Ctx) {
        let (w, h) = (c.ui.w, c.ui.h);
        let mut cands: Vec<(bool, Rect)> = self.ch.pills.iter().filter(|p| c.ui.alive(p.root) && c.ui.n(p.root).shown && movable(p.kind)).map(|p| (matches!(p.kind, PillKind::Arrow(_) | PillKind::HaloName | PillKind::HaloWindow | PillKind::HaloFile), c.ui.n(p.root).rect)).collect();
        cands.sort_by_key(|(second, _)| *second);
        let Some((_, r)) = cands.first().copied() else { return };
        self.t_drag_hold(c, (r.cx(), r.cy()), (w / 2.0, h / 2.0));
    }
    /// Everything that must never happen to the bars, as text (empty = all is well): two bars on each other, a bar
    /// (partly) outside the window, a bar too small to take.
    pub fn t_overlaps(&self, ui: &Ui) -> Vec<String> {
        let boxes: Vec<(&str, Rect)> = self.ch.pills.iter().filter(|p| ui.alive(p.root) && ui.n(p.root).shown && p.kind != PillKind::InkBottom).map(|p| (p.id, Self::pill_box(ui, p))).collect();
        let mut out = Vec::new();
        for i in 0..boxes.len() {
            for j in i + 1..boxes.len() {
                let (a, b) = (boxes[i].1, boxes[j].1);
                if a.x < b.r() - 0.5 && b.x < a.r() - 0.5 && a.y < b.b() - 0.5 && b.y < a.b() - 0.5 {
                    out.push(format!("{} / {}", boxes[i].0, boxes[j].0));
                }
            }
            let a = boxes[i].1;
            if a.x < -0.5 || a.y < -0.5 || a.r() > ui.w + 0.5 || a.b() > ui.h + 0.5 {
                out.push(format!("{} outside the window ({:.0},{:.0} {:.0}x{:.0} in {:.0}x{:.0})", boxes[i].0, a.x, a.y, a.w, a.h, ui.w, ui.h));
            }
            if a.w < 8.0 || a.h < 8.0 {
                out.push(format!("{} has no size ({:.0}x{:.0})", boxes[i].0, a.w, a.h));
            }
        }
        out
    }
}

/// Where a dragged bar goes: `r` is where the pointer holds it. Guides first (the window's edge lines and centre
/// lines, the other bars' edges and centres, the gap beside a neighbour) when one is within `SNAP`, else the grid
/// (every `GRID` DIPs, counted from the window edge the bar's middle is nearer to: the edge its saved place is tied
/// to, so a bar on the grid is on it again in a window of another size). `free` = no snapping at all.
/// Returns the place and the guide lines to show: the x of an upright one, the y of a level one.
fn snap(mut r: Rect, obstacles: &[Rect], w: f32, h: f32, free: bool) -> (Rect, Option<f32>, Option<f32>) {
    r.x = r.x.clamp(4.0, (w - r.w - 4.0).max(4.0));
    r.y = r.y.clamp(4.0, (h - r.h - 4.0).max(4.0));
    if free {
        return (r, None, None);
    }
    // (value for the bar's left / top edge, where the line is drawn)
    let mut sx: Vec<(f32, f32)> = vec![(EDGE, EDGE), (w - EDGE - r.w, w - EDGE), ((w - r.w) / 2.0, w / 2.0)];
    let mut sy: Vec<(f32, f32)> = vec![(EDGE, EDGE), (h - EDGE - r.h, h - EDGE), ((h - r.h) / 2.0, h / 2.0)];
    for o in obstacles {
        sx.extend([(o.x, o.x), (o.r() - r.w, o.r()), (o.cx() - r.w / 2.0, o.cx())]);
        sy.extend([(o.y, o.y), (o.b() - r.h, o.b()), (o.cy() - r.h / 2.0, o.cy())]);
        // beside or above / under a neighbour: the gap two bars keep
        if r.y < o.b() + 24.0 && o.y - 24.0 < r.b() {
            sx.extend([(o.r() + GAP, o.r() + GAP / 2.0), (o.x - GAP - r.w, o.x - GAP / 2.0)]);
        }
        if r.x < o.r() + 24.0 && o.x - 24.0 < r.r() {
            sy.extend([(o.b() + GAP, o.b() + GAP / 2.0), (o.y - GAP - r.h, o.y - GAP / 2.0)]);
        }
    }
    // (only places inside the window count: a bar across the window has its edges outside)
    let near = |c: &[(f32, f32)], v: f32, max: f32| c.iter().copied().filter(|(s, _)| *s >= 4.0 - 0.01 && *s <= max + 0.01 && (s - v).abs() <= SNAP).min_by(|a, b| (a.0 - v).abs().partial_cmp(&(b.0 - v).abs()).unwrap());
    let grid = |v: f32, len: f32, size: f32| -> f32 {
        if v + size / 2.0 <= len / 2.0 {
            ((v / GRID).round() * GRID).max(GRID)
        } else {
            len - size - (((len - size - v) / GRID).round() * GRID).max(GRID)
        }
    };
    let (mut gx, mut gy) = (None, None);
    match near(&sx, r.x, w - r.w - 4.0) {
        Some((s, l)) => {
            r.x = s;
            gx = Some(l);
        }
        None => r.x = grid(r.x, w, r.w),
    }
    match near(&sy, r.y, h - r.h - 4.0) {
        Some((s, l)) => {
            r.y = s;
            gy = Some(l);
        }
        None => r.y = grid(r.y, h, r.h),
    }
    (r, gx, gy)
}

fn hits(r: &Rect, o: &Rect) -> bool {
    r.x < o.r() + GAP - 0.01 && o.x - GAP + 0.01 < r.r() && r.y < o.b() + GAP - 0.01 && o.y - GAP + 0.01 < r.b()
}

/// The nearest place for `r` that is inside the window and clear of every obstacle (by `GAP`), or None if a few
/// pushes don't find one (while dragging the caller keeps the last good place).
fn settle(mut r: Rect, obstacles: &[Rect], w: f32, h: f32) -> Option<Rect> {
    if r.w > w - 8.0 + 0.01 || r.h > h - 8.0 + 0.01 {
        return None;
    }
    r.x = r.x.clamp(4.0, (w - r.w - 4.0).max(4.0));
    r.y = r.y.clamp(4.0, (h - r.h - 4.0).max(4.0));
    for _ in 0..8 {
        let Some(o) = obstacles.iter().find(|o| hits(&r, o)) else { return Some(r) };
        // the shortest way out of this one that stays in the window
        let moves = [(o.x - GAP - r.w - r.x, 0.0), (o.r() + GAP - r.x, 0.0), (0.0, o.y - GAP - r.h - r.y), (0.0, o.b() + GAP - r.y)];
        let mut best: Option<(f32, f32)> = None;
        for (dx, dy) in moves {
            let (nx, ny) = (r.x + dx, r.y + dy);
            if nx < 4.0 - 0.01 || ny < 4.0 - 0.01 || nx + r.w > w - 4.0 + 0.01 || ny + r.h > h - 4.0 + 0.01 {
                continue;
            }
            if best.map(|(bx, by): (f32, f32)| dx.abs() + dy.abs() < bx.abs() + by.abs()).unwrap_or(true) {
                best = Some((dx, dy));
            }
        }
        let (dx, dy) = best?;
        r.x += dx;
        r.y += dy;
    }
    if obstacles.iter().any(|o| hits(&r, o)) { None } else { Some(r) }
}

/// Like `settle`, but it does not give up after a few pushes: when they find nothing, the whole window is searched
/// (every 12 DIPs) for the free place nearest to where `r` wants to be. None = there is no room for it at all.
fn free_spot(r: Rect, obstacles: &[Rect], w: f32, h: f32) -> Option<Rect> {
    if let Some(ok) = settle(r, obstacles, w, h) {
        return Some(ok);
    }
    if r.w > w - 8.0 + 0.01 || r.h > h - 8.0 + 0.01 {
        return None;
    }
    let mut best: Option<(f32, Rect)> = None;
    let (mut y, y1) = (4.0f32, h - r.h - 4.0);
    while y <= y1 + 0.01 {
        let (mut x, x1) = (4.0f32, w - r.w - 4.0);
        while x <= x1 + 0.01 {
            let c = Rect::new(x, y, r.w, r.h);
            if !obstacles.iter().any(|o| hits(&c, o)) {
                let d = (x - r.x).abs() + (y - r.y).abs();
                if best.map(|(bd, _)| d < bd).unwrap_or(true) {
                    best = Some((d, c));
                }
            }
            x += 12.0;
        }
        y += 12.0;
    }
    best.map(|(_, c)| c)
}
