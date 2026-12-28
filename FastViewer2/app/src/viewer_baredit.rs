// The bar editor's model (phase 4a): what Settings > Buttons and the edit mode over the picture change.
// Everything is kept in the settings lines the bars are built from (viewer_bars.rs):
//   bar.<look>.<pill>=id,id|id,...      a pill's buttons, "|" between its groups
//   bar.<look>.<pill>=off               the whole pill off
//   bar.<look>.<pill>.at=<h>,<v>,<x>,<y>  where a floating pill sits: h = left | center | right, v = top | middle |
//                                       bottom, x / y = DIPs from that edge (from the middle for center / middle)
// <look> is the set of bars (halo, ink, neutral, classic), so each kind of look keeps its own arrangement.
// 1.x's hide= line is still read: a button hidden there is left off a pill that has no line of its own yet.
use super::bars::{Item, PillKind};
use super::*;
use crate::util::Rect;

/// A pill as the editor lists it: its rows are its buttons now (in order), then the ones switched off.
pub struct PillEdit {
    pub id: &'static str,
    pub name: &'static str,
    /// Shown for photos (false), videos and songs (true) or both (None).
    pub av: Option<bool>,
    pub on: bool,
    pub movable: bool,
    pub rows: Vec<(Item, bool)>,
}

pub fn item_name(i: Item) -> &'static str {
    match i {
        Item::Open => fvlang::t("bar.open"),
        Item::Delete => fvlang::t("btn.delete"),
        Item::Copy => fvlang::t("action.copy"),
        Item::Rotate => fvlang::t("item.rotate"),
        Item::More => fvlang::t("item.more"),
        Item::Info => fvlang::t("action.info"),
        Item::Mini => fvlang::t("action.mini"),
        Item::OpenWith => fvlang::t("bar.openWith"),
        Item::ShowFolder => fvlang::t("card.showInFolder"),
        Item::Grid => fvlang::t("item.grid"),
        Item::Slideshow => fvlang::t("action.slideshow"),
        Item::ZoomOut => fvlang::t("action.zoomOut"),
        Item::ZoomSlider => fvlang::t("item.zoomSlider"),
        Item::ZoomIn => fvlang::t("action.zoomIn"),
        Item::ZoomPct => fvlang::t("item.zoomLevel"),
        Item::Fit => fvlang::t("action.fit"),
        Item::Full => fvlang::t("action.fullscreen"),
        Item::Minimize => fvlang::t("bar.minimize"),
        Item::Maximize => fvlang::t("bar.maximize"),
        Item::Close => fvlang::t("bar.close"),
        Item::Prev => fvlang::t("bar.previous"),
        Item::Next => fvlang::t("bar.next"),
        Item::Play => fvlang::t("item.playPause"),
        Item::SkipBack => fvlang::t("item.skipBack"),
        Item::SkipFwd => fvlang::t("item.skipFwd"),
        Item::Mute => fvlang::t("menu.mute"),
        Item::Volume => fvlang::t("item.volume"),
        Item::Repeat => fvlang::t("menu.repeat"),
        Item::Speed => fvlang::t("menu.speed"),
        Item::VideoMore => fvlang::t("item.videoMore"),
        Item::Time => fvlang::t("item.time"),
        Item::Seek => fvlang::t("item.seek"),
        Item::Duration => fvlang::t("item.length"),
        Item::Title => fvlang::t("item.title"),
        Item::Facts => fvlang::t("item.details"),
        Item::Divider => fvlang::t("item.divider"),
        Item::Gap => fvlang::t("item.gap"),
        Item::Flex => fvlang::t("item.space"),
        Item::HoldSpeed => fvlang::t("bar.speedHold"),
    }
}

pub fn item_icon(i: Item) -> char {
    match i {
        Item::Open => I_OPEN,
        Item::Delete => I_DELETE,
        Item::Copy => I_COPY,
        Item::Rotate => I_ROTATE,
        Item::More | Item::VideoMore => I_MORE,
        Item::Info => I_INFO,
        Item::Mini => I_MINI,
        Item::OpenWith => I_OPENWITH,
        Item::ShowFolder => I_FOLDER,
        Item::Grid => I_GRID,
        Item::Slideshow => I_SLIDESHOW,
        Item::ZoomOut => I_ZOUT,
        Item::ZoomIn => I_ZIN,
        Item::ZoomSlider => '\u{F1D9}',
        Item::ZoomPct => '\u{E721}',
        Item::Fit => I_FIT,
        Item::Full => I_FULL,
        Item::Minimize => I_MIN,
        Item::Maximize => I_MAX,
        Item::Close => I_CLOSE,
        Item::Prev => I_PREV,
        Item::Next => I_NEXT,
        Item::Play => I_PLAY,
        Item::SkipBack => '\u{E892}',
        Item::SkipFwd => '\u{E893}',
        Item::Mute => '\u{F1AD}',
        Item::Volume => '\u{E767}',
        Item::Repeat => '\u{E8EE}',
        Item::Speed => '\u{F1B1}',
        Item::Time => '\u{E916}',
        Item::Seek => '\u{E76F}',
        Item::Duration => '\u{F1DA}',
        Item::Title => I_PICTURE,
        Item::Facts => '\u{F1D2}',
        Item::Divider | Item::Gap | Item::Flex => ' ',
        Item::HoldSpeed => '\u{F1A4}',
    }
}

/// Buttons the editor lists (dividers, gaps and the stretch stay where the design put them).
pub fn listable(i: Item) -> bool {
    !matches!(i, Item::Divider | Item::Gap | Item::Flex)
}

/// The window's own buttons stay on their bar (a window you can't close or move is no arrangement).
pub fn fixed(i: Item) -> bool {
    matches!(i, Item::Minimize | Item::Maximize | Item::Close)
}

pub fn pill_name(id: &str, k: PillKind) -> &'static str {
    match (id, k) {
        ("file", _) => fvlang::t("pill.fileButtons"),
        ("name", _) => fvlang::t("pill.fileName"),
        ("window", _) => fvlang::t("pill.windowButtons"),
        ("top", _) => fvlang::t("pill.top"),
        ("bottom", _) => fvlang::t("pill.bottom"),
        ("photo", _) => fvlang::t("pill.photo"),
        ("video", _) => fvlang::t("pill.video"),
        ("previous", _) => fvlang::t("pill.arrowLeft"),
        ("next", _) => fvlang::t("pill.arrowRight"),
        ("hold", _) => fvlang::t("bar.speedHoldTip"),
        _ => fvlang::t("pill.bar"),
    }
}

/// Pills that float (they can be dragged to another place); bars across the window stay where they are.
pub fn movable(k: PillKind) -> bool {
    matches!(k, PillKind::HaloFile | PillKind::HaloName | PillKind::HaloWindow | PillKind::HaloPhoto | PillKind::HaloVideo | PillKind::NeutralPhoto | PillKind::NeutralVideo | PillKind::Arrow(_) | PillKind::Hold)
}

/// 1.x's hide= ids -> the buttons they mean here.
pub fn hide_items(id: &str) -> &'static [Item] {
    match id {
        "OpenBtn" => &[Item::Open],
        "DeleteBtn" => &[Item::Delete],
        "CopyBtn" => &[Item::Copy],
        "RotateBtn" => &[Item::Rotate],
        "MiniBtn" => &[Item::Mini],
        "OpenWithBtn" => &[Item::OpenWith],
        "SlideshowBtn" => &[Item::Slideshow],
        "GridBtn" => &[Item::Grid],
        "FileFacts" => &[Item::Facts],
        "InfoBtn" => &[Item::Info],
        "FitBtn" => &[Item::Fit],
        "ZoomBtn" => &[Item::ZoomPct],
        "ZoomGroup" => &[Item::ZoomOut, Item::ZoomSlider, Item::ZoomIn],
        "FullBtn" => &[Item::Full],
        "PlayBtn" => &[Item::Play],
        "BackBtn" => &[Item::SkipBack],
        "FwdBtn" => &[Item::SkipFwd],
        "VolBtn" => &[Item::Mute, Item::Volume],
        "LoopBtn" => &[Item::Repeat],
        _ => &[],
    }
}

/// A pill's place: (h, v, x, y) as in the `.at` line.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct At {
    pub h: Align,
    pub v: Align,
    pub x: f32,
    pub y: f32,
}

impl At {
    pub fn parse(s: &str) -> Option<At> {
        let p: Vec<&str> = s.split(',').map(|x| x.trim()).collect();
        if p.len() != 4 {
            return None;
        }
        let h = match p[0] {
            "left" => Align::Start,
            "center" => Align::Center,
            "right" => Align::End,
            _ => return None,
        };
        let v = match p[1] {
            "top" => Align::Start,
            "middle" => Align::Center,
            "bottom" => Align::End,
            _ => return None,
        };
        let x = p[2].parse::<f32>().ok().filter(|x| x.is_finite())?.clamp(-4000.0, 4000.0);
        let y = p[3].parse::<f32>().ok().filter(|x| x.is_finite())?.clamp(-4000.0, 4000.0);
        Some(At { h, v, x, y })
    }
    pub fn line(&self) -> String {
        let h = match self.h {
            Align::Start => "left",
            Align::End => "right",
            _ => "center",
        };
        let v = match self.v {
            Align::Start => "top",
            Align::End => "bottom",
            _ => "middle",
        };
        format!("{h},{v},{:.0},{:.0}", self.x, self.y)
    }
    /// The place for a pill whose box is `r` in a window `w` x `h`: tied to the edges it is nearest to, so it keeps
    /// its distance from them when the window is resized.
    pub fn from_rect(r: Rect, w: f32, h: f32) -> At {
        let (cx, cy) = (r.cx(), r.cy());
        let (ah, x) = if (cx - w / 2.0).abs() <= 2.0 { (Align::Center, 0.0) } else if cx < w / 3.0 { (Align::Start, r.x) } else if cx > w * 2.0 / 3.0 { (Align::End, w - r.r()) } else { (Align::Center, cx - w / 2.0) };
        let (av, y) = if (cy - h / 2.0).abs() <= 2.0 { (Align::Center, 0.0) } else if cy < h / 3.0 { (Align::Start, r.y) } else if cy > h * 2.0 / 3.0 { (Align::End, h - r.b()) } else { (Align::Center, cy - h / 2.0) };
        At { h: ah, v: av, x: x.round(), y: y.round() }
    }
}

impl Viewer {
    pub(super) fn bar_key(&self, t: &Theme, pill: &str) -> String {
        format!("bar.{}.{}", bars::look_key(t), pill)
    }

    /// Every pill of the look's bars for the editor (photo and video pills both), with its rows.
    pub(super) fn bar_model(&self, t: &Theme) -> Vec<PillEdit> {
        let mut out: Vec<PillEdit> = Vec::new();
        for av in [false, true] {
            let now = bars::pills(&self.s, t, av, false);
            let def = bars::default_pills(t, av, false);
            for p in &now {
                // the same pill for photos and videos (top bars, arrows): once
                let both = matches!(p.id, "file" | "name" | "window" | "top" | "previous" | "next");
                if out.iter().any(|x| x.id == p.id) && (both || p.id == "bottom") {
                    // the classic bottom bar differs a little between photos and videos (zoom buttons): its photo list
                    // is the one edited
                    continue;
                }
                let mut rows: Vec<(Item, bool)> = p.sections.iter().flatten().map(|(i, _)| *i).filter(|i| listable(*i)).map(|i| (i, true)).collect();
                if let Some(d) = def.iter().find(|d| d.id == p.id) {
                    for (i, _) in d.sections.iter().flatten() {
                        if listable(*i) && !rows.iter().any(|(x, _)| x == i) {
                            rows.push((*i, false));
                        }
                    }
                }
                // a button that is on none of this look's bars by design can still be added to the main pills
                if matches!(p.id, "file" | "top" | "photo" | "video" | "window" | "bottom") {
                    let extra: &[Item] = if p.id == "video" { &[Item::Full, Item::Info, Item::Mini] } else if matches!(p.id, "photo" | "bottom") { &[Item::Slideshow, Item::Info, Item::Grid, Item::Full, Item::Fit] } else { &[Item::ShowFolder, Item::Info, Item::Mini, Item::OpenWith, Item::Grid, Item::Slideshow, Item::Full] };
                    for i in extra {
                        if !rows.iter().any(|(x, _)| x == i) {
                            rows.push((*i, false));
                        }
                    }
                }
                out.push(PillEdit { id: p.id, name: pill_name(p.id, p.kind), av: if both || p.id == "bottom" { None } else { Some(av) }, on: p.on, movable: movable(p.kind), rows });
            }
        }
        out
    }

    /// A pill's groups as they are now (with the settings' line applied), for the photo or the video set.
    fn bar_sections(&self, t: &Theme, pill: &str) -> Option<(Vec<Vec<Item>>, bool)> {
        for av in [self.is_av(), !self.is_av()] {
            if let Some(p) = bars::pills(&self.s, t, av, false).into_iter().find(|p| p.id == pill) {
                return Some((p.sections.iter().map(|s| s.iter().map(|(i, _)| *i).collect()).collect(), p.on));
            }
        }
        None
    }

    fn bar_write(&mut self, t: &Theme, pill: &str, secs: &[Vec<Item>]) {
        let line = secs.iter().map(|s| s.iter().map(|i| i.id()).collect::<Vec<_>>().join(",")).collect::<Vec<_>>().join("|");
        let key = self.bar_key(t, pill);
        self.s.set_line(&key, &line);
        self.save();
    }

    /// Switches a whole pill off or on again (on: its line is its own buttons again, as they were designed or left).
    pub(super) fn bar_set_pill(&mut self, t: &Theme, pill: &str, on: bool) {
        let key = self.bar_key(t, pill);
        if on {
            // the buttons it had before it was switched off are not kept in "off": back to the design
            if self.s.line(&key) == Some("off") {
                self.s.remove_line(&key);
            }
            // still off: hidden by 1.x's shared hide= / arrows=0 (the side arrows), which counts only for a pill with
            // no line of its own: it gets its designed buttons as its own line, and that line wins (16 Dec
            // report: the "Arrow on the left / right" switches didn't react with both arrows hidden). 1.x's file stays.
            let still_off = bars::pills(&self.s, t, self.is_av(), false).into_iter().chain(bars::pills(&self.s, t, !self.is_av(), false)).find(|p| p.id == pill).is_some_and(|p| !p.on);
            if still_off && !crate::util::flag("--arrow-switch-old") {
                if let Some(d) = bars::default_pills(t, self.is_av(), false).into_iter().chain(bars::default_pills(t, !self.is_av(), false)).find(|p| p.id == pill) {
                    let line = d.sections.iter().map(|sec| sec.iter().map(|(i, _)| i.id()).collect::<Vec<_>>().join(",")).collect::<Vec<_>>().join("|");
                    self.s.set_line(&key, &line);
                }
            }
        } else {
            self.s.set_line(&key, "off");
        }
        self.save();
    }

    /// Puts a button on a pill (at `at` among all its buttons; None = where the design has it, else at the end of
    /// its last group) or takes it off (it stays reachable in the "..." menus and on its key).
    pub(super) fn bar_set_item(&mut self, t: &Theme, pill: &str, item: Item, on: bool, at: Option<usize>) {
        let Some((mut secs, _)) = self.bar_sections(t, pill) else { return };
        for s in secs.iter_mut() {
            s.retain(|i| *i != item);
        }
        if on {
            let def = bars::default_pills(t, self.is_av(), false).into_iter().chain(bars::default_pills(t, !self.is_av(), false)).find(|p| p.id == pill);
            let home = def.as_ref().and_then(|d| d.sections.iter().position(|s| s.iter().any(|(i, _)| *i == item)));
            match at {
                Some(n) => {
                    // the n-th place counted over the pill's groups
                    let mut left = n;
                    let mut done = false;
                    for s in secs.iter_mut() {
                        if left <= s.len() {
                            s.insert(left, item);
                            done = true;
                            break;
                        }
                        left -= s.len();
                    }
                    if !done {
                        if let Some(s) = secs.last_mut() {
                            s.push(item);
                        }
                    }
                }
                None => {
                    let si = home.unwrap_or(secs.len().saturating_sub(1)).min(secs.len().saturating_sub(1));
                    // before the "..." button if the group ends in one (it stays last), else at the end
                    if let Some(s) = secs.get_mut(si) {
                        let pos = s.iter().position(|i| matches!(i, Item::More | Item::VideoMore)).unwrap_or(s.len());
                        s.insert(pos, item);
                    }
                }
            }
        }
        self.bar_write(t, pill, &secs);
    }

    /// Moves a button one place earlier (-1) or later (+1) on its pill; over a group's end it goes into the next group.
    pub(super) fn bar_move_item(&mut self, t: &Theme, pill: &str, item: Item, d: i32) {
        let Some((mut secs, _)) = self.bar_sections(t, pill) else { return };
        let Some(si) = secs.iter().position(|s| s.contains(&item)) else { return };
        let i = secs[si].iter().position(|x| *x == item).unwrap();
        if d < 0 {
            if i > 0 {
                secs[si].swap(i, i - 1);
            } else if si > 0 {
                secs[si].remove(0);
                secs[si - 1].push(item);
            }
        } else if i + 1 < secs[si].len() {
            secs[si].swap(i, i + 1);
        } else if si + 1 < secs.len() {
            secs[si].pop();
            secs[si + 1].insert(0, item);
        }
        self.bar_write(t, pill, &secs);
    }

    /// Every bar of this look back to the look's own design: buttons, switched-off pills and places.
    pub(super) fn bar_reset(&mut self, t: &Theme) {
        let prefix = format!("bar.{}.", bars::look_key(t));
        self.s.remove_prefix(&prefix);
        // 1.x's hide= goes too: "All buttons" and Reset bring EVERY button back (until 1 Dec 2026 a button hidden in
        // 1.x stayed hidden). 1.x itself reads the same: no hide= = every button.
        self.s.remove_line("hide");
        self.save();
    }

    /// 1.x's presets on this look's bars: 0 = all buttons (the design), 1 = Essentials, 2 = Minimal.
    pub(super) fn bar_preset(&mut self, t: &Theme, preset: usize) {
        self.bar_reset(t);
        if preset == 0 {
            return;
        }
        let drop: &[Item] = if preset == 1 {
            &[Item::Copy, Item::Mini, Item::Slideshow, Item::Facts, Item::Fit, Item::ZoomOut, Item::ZoomSlider, Item::ZoomIn, Item::SkipBack, Item::SkipFwd, Item::Repeat]
        } else {
            &[Item::Open, Item::Delete, Item::Copy, Item::Rotate, Item::Mini, Item::OpenWith, Item::ShowFolder, Item::Slideshow, Item::Grid, Item::Facts, Item::Info, Item::Fit, Item::ZoomPct, Item::ZoomOut, Item::ZoomSlider, Item::ZoomIn, Item::Full, Item::SkipBack, Item::SkipFwd, Item::Mute, Item::Volume, Item::Repeat, Item::Speed]
        };
        let mut seen: Vec<&str> = Vec::new();
        for av in [false, true] {
            for p in bars::default_pills(t, av, false) {
                // a pill both sets have (the top bars, 1.x's bottom bar): its photo list is the one written
                if seen.contains(&p.id) {
                    continue;
                }
                seen.push(p.id);
                let secs: Vec<Vec<Item>> = p.sections.iter().map(|s| s.iter().map(|(i, _)| *i).filter(|i| !drop.contains(i)).collect()).collect();
                if secs.iter().flatten().count() != p.sections.iter().flatten().count() {
                    let key = self.bar_key(t, p.id);
                    if preset == 2 && matches!(p.id, "previous" | "next") {
                        self.s.set_line(&key, "off");
                    } else {
                        let line = secs.iter().map(|s| s.iter().map(|i| i.id()).collect::<Vec<_>>().join(",")).collect::<Vec<_>>().join("|");
                        self.s.set_line(&key, &line);
                    }
                } else if preset == 2 && matches!(p.id, "previous" | "next") {
                    let key = self.bar_key(t, p.id);
                    self.s.set_line(&key, "off");
                }
            }
        }
        self.save();
    }

    /// Has this look's set of bars any line of its own (the editor's "Reset" has something to do)?
    pub(super) fn bar_changed(&self, t: &Theme) -> bool {
        let prefix = format!("bar.{}.", bars::look_key(t));
        // (1.x's hide= counts: Reset brings those buttons back)
        self.s.lines_with_prefix(&prefix).next().is_some() || self.s.line("hide").map(|h| !h.trim().is_empty()).unwrap_or(false)
    }

    pub(super) fn bar_place(&self, t: &Theme, pill: &str) -> Option<At> {
        self.s.line(&format!("{}.at", self.bar_key(t, pill))).and_then(At::parse)
    }
    pub(super) fn bar_set_place(&mut self, t: &Theme, pill: &str, at: Option<At>) {
        let key = format!("{}.at", self.bar_key(t, pill));
        match at {
            Some(a) => self.s.set_line(&key, &a.line()),
            None => self.s.remove_line(&key),
        }
        self.save();
    }

    pub fn t_strip_shown(&self, ui: &Ui) -> bool {
        self.grid.strip.map(|i| ui.alive(i) && ui.n(i).shown).unwrap_or(false)
    }
    pub fn t_bar_key(&self, ui: &Ui, pill: &str) -> String {
        self.bar_key(&ui.theme, pill)
    }
    pub fn t_look_key(&self, ui: &Ui) -> &'static str {
        bars::look_key(&ui.theme)
    }
    pub fn t_rebuild_bars(&mut self, c: &mut Ctx) {
        self.build_chrome(c.ui);
    }
    pub fn t_bar_line(&self, ui: &Ui, pill: &str) -> String {
        let t = &ui.theme;
        format!("{:?} at {:?}", self.s.line(&self.bar_key(t, pill)), self.s.line(&format!("{}.at", self.bar_key(t, pill))))
    }
    pub fn t_bar_buttons(&self, ui: &Ui) -> String {
        // the buttons on screen now, bar by bar (roots in building order), by their names
        let mut out = Vec::new();
        for &root in &self.ch.roots {
            if !ui.alive(root) || !ui.n(root).shown {
                continue;
            }
            let mut names = Vec::new();
            let mut stack = vec![root];
            let mut order = Vec::new();
            while let Some(n) = stack.pop() {
                order.push(n);
                for &k in ui.n(n).children.iter().rev() {
                    stack.push(k);
                }
            }
            for n in order {
                if self.ch.acts.contains_key(&n) && ui.n(n).shown {
                    names.push(ui.n(n).name.clone());
                }
            }
            if !names.is_empty() {
                out.push(format!("[{}]", names.join(", ")));
            }
        }
        out.join(" ")
    }
}
