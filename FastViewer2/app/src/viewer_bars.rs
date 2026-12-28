// Every bar and pill is built from a list (phase 2, for phase 4a's bar editor): a look has pills, a pill has
// sections, a section is a list of items (buttons and the few other pieces: name, facts, time bar...), each with the
// window width below which it steps aside (it then appears under "Hidden to make room" in "...").
//
// The lists come from `default_pills` (the designed bars of each look) and can be overridden per pill by settings
// lines, which is all the editor will have to write:
//   bar.<look>.<pill>=<item>,<item>|<item>,...   ("|" between sections; an item may end in "@<width>")
//   bar.<look>.<pill>=off                        (the whole pill off)
// e.g. bar.halo.window=mini,openWith,divider,minimize,maximize,close. Ids: see `Item::id`. Unknown ids are skipped.
use super::*;

/// What can sit in a pill. The ids (`id`) are stable: they are what settings lines name.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Item {
    Open,
    Delete,
    Copy,
    Rotate,
    More,
    Info,
    Mini,
    OpenWith,
    ShowFolder,
    Grid,
    Slideshow,
    ZoomOut,
    ZoomSlider,
    ZoomIn,
    ZoomPct,
    Fit,
    Full,
    Minimize,
    Maximize,
    Close,
    Prev,
    Next,
    Play,
    SkipBack,
    SkipFwd,
    Mute,
    Volume,
    Repeat,
    Speed,
    VideoMore,
    Time,
    Seek,
    Duration,
    Title,
    Facts,
    Divider,
    Gap,
    Flex,
    /// "2x" while the mouse is held on a playing video (its own pill, "hold"; round 3, 6 Dec 2026: the 2x also moves in
    /// the edit mode)
    HoldSpeed,
}

const ITEMS: [(Item, &str); 39] = [
    (Item::Open, "open"),
    (Item::Delete, "delete"),
    (Item::Copy, "copy"),
    (Item::Rotate, "rotate"),
    (Item::More, "more"),
    (Item::Info, "info"),
    (Item::Mini, "mini"),
    (Item::OpenWith, "openWith"),
    (Item::ShowFolder, "showFolder"),
    (Item::Grid, "grid"),
    (Item::Slideshow, "slideshow"),
    (Item::ZoomOut, "zoomOut"),
    (Item::ZoomSlider, "zoomSlider"),
    (Item::ZoomIn, "zoomIn"),
    (Item::ZoomPct, "zoomPct"),
    (Item::Fit, "fit"),
    (Item::Full, "fullscreen"),
    (Item::Minimize, "minimize"),
    (Item::Maximize, "maximize"),
    (Item::Close, "close"),
    (Item::Prev, "previous"),
    (Item::Next, "next"),
    (Item::Play, "play"),
    (Item::SkipBack, "skipBack"),
    (Item::SkipFwd, "skipForward"),
    (Item::Mute, "mute"),
    (Item::Volume, "volume"),
    (Item::Repeat, "repeat"),
    (Item::Speed, "speed"),
    (Item::VideoMore, "videoMore"),
    (Item::Time, "time"),
    (Item::Seek, "seek"),
    (Item::Duration, "duration"),
    (Item::Title, "title"),
    (Item::Facts, "facts"),
    (Item::Divider, "divider"),
    (Item::Gap, "gap"),
    (Item::Flex, "flex"),
    (Item::HoldSpeed, "holdSpeed"),
];

impl Item {
    pub fn id(self) -> &'static str {
        ITEMS.iter().find(|(i, _)| *i == self).map(|(_, s)| *s).unwrap_or("")
    }
    pub fn from_id(s: &str) -> Option<Item> {
        ITEMS.iter().find(|(_, x)| *x == s).map(|(i, _)| *i)
    }
}

/// The container a pill is (its shape and place belong to the look's design).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum PillKind {
    NeutralTop,
    NeutralPhoto,
    NeutralVideo,
    /// 1.x's bottom bar across the window (Photos, Clean, Midnight): left | middle | right.
    ClassicBottom,
    HaloFile,
    HaloName,
    HaloWindow,
    HaloPhoto,
    HaloVideo,
    InkTop,
    InkBottom,
    Arrow(bool),
    Mini,
    /// The "2x" shown while the mouse is held on a playing video (top middle by design; moved, hidden and reset in the
    /// edit mode like the other floating pills). Seen only while held, and always in the edit mode.
    Hold,
}

/// One pill: an id (settings lines), its container, whether it is shown, a window width below which it steps aside,
/// and its sections of items (item, width below which it steps aside; 0 = never).
pub struct Pill {
    pub id: &'static str,
    pub kind: PillKind,
    pub on: bool,
    pub min_w: f32,
    pub sections: Vec<Vec<(Item, f32)>>,
}

fn s(items: &[(Item, f32)]) -> Vec<(Item, f32)> {
    items.to_vec()
}

use Item as I;

/// The designed bars of a look (DIRECTION.md), for photos or for videos and songs.
pub fn default_pills(t: &Theme, av: bool, mini: bool) -> Vec<Pill> {
    let p = |id: &'static str, kind: PillKind, min_w: f32, sections: Vec<Vec<(Item, f32)>>| Pill { id, kind, on: true, min_w, sections };
    if mini {
        return vec![p("mini", PillKind::Mini, 0.0, vec![if av { s(&[(I::Play, 0.0), (I::Mini, 0.0), (I::Close, 0.0)]) } else { s(&[(I::Mini, 0.0), (I::Close, 0.0)]) }])];
    }
    let arrows = |v: &mut Vec<Pill>| {
        v.push(p("previous", PillKind::Arrow(false), 0.0, vec![s(&[(I::Prev, 0.0)])]));
        v.push(p("next", PillKind::Arrow(true), 0.0, vec![s(&[(I::Next, 0.0)])]));
    };
    let mut v = match t.layout {
        Layout::Classic if t.photo_bar_full => {
            // 1.x's bars (Photos, Clean, Midnight, a Custom look on them): Open / Open with with their labels at the top,
            // the file's facts, Info and zoom in a bottom bar across the window; a video's controls float above it
            let top = p("top", PillKind::NeutralTop, 0.0, vec![s(&[(I::Open, 0.0), (I::Delete, 0.0), (I::Copy, 470.0), (I::Rotate, 440.0), (I::More, 0.0), (I::Flex, 0.0), (I::Title, 560.0), (I::Flex, 0.0), (I::Mini, 0.0), (I::OpenWith, 520.0), (I::Gap, 0.0), (I::Minimize, 0.0), (I::Maximize, 0.0), (I::Close, 0.0)])]);
            let right: &[(Item, f32)] = if av { &[(I::Full, 0.0)] } else { &[(I::Fit, 0.0), (I::ZoomPct, 0.0), (I::ZoomOut, 560.0), (I::ZoomSlider, 640.0), (I::ZoomIn, 560.0), (I::Divider, 0.0), (I::Full, 0.0)] };
            let bottom = p("bottom", PillKind::ClassicBottom, 0.0, vec![s(&[(I::Slideshow, 0.0), (I::Grid, 480.0), (I::Facts, 700.0)]), s(&[(I::Info, 0.0)]), s(right)]);
            let mut v = vec![top, bottom];
            if av {
                v.push(p("video", PillKind::NeutralVideo, 0.0, vec![s(&[(I::Play, 0.0), (I::SkipBack, 560.0), (I::SkipFwd, 560.0), (I::Mute, 0.0), (I::Volume, 700.0), (I::Divider, 700.0), (I::Time, 0.0), (I::Seek, 0.0), (I::Duration, 0.0), (I::Repeat, 520.0), (I::Speed, 620.0), (I::VideoMore, 0.0)])]));
            }
            v
        }
        Layout::Classic => {
            let top = p("top", PillKind::NeutralTop, 0.0, vec![s(&[(I::Open, 0.0), (I::Delete, 0.0), (I::Copy, 470.0), (I::Rotate, 440.0), (I::More, 0.0), (I::Flex, 0.0), (I::Title, 560.0), (I::Flex, 0.0), (I::Mini, 0.0), (I::Info, 0.0), (I::Gap, 0.0), (I::Minimize, 0.0), (I::Maximize, 0.0), (I::Close, 0.0)])]);
            let bottom = if av {
                p("video", PillKind::NeutralVideo, 0.0, vec![s(&[(I::Play, 0.0), (I::SkipBack, 560.0), (I::SkipFwd, 560.0), (I::Mute, 0.0), (I::Volume, 700.0), (I::Divider, 700.0), (I::Time, 0.0), (I::Seek, 0.0), (I::Duration, 0.0), (I::Repeat, 520.0), (I::Speed, 620.0), (I::VideoMore, 0.0), (I::Full, 0.0)])])
            } else {
                p("photo", PillKind::NeutralPhoto, 0.0, vec![s(&[(I::Grid, 480.0), (I::Slideshow, 0.0), (I::Divider, 0.0), (I::ZoomOut, 0.0), (I::ZoomSlider, 600.0), (I::ZoomIn, 0.0), (I::ZoomPct, 0.0), (I::Fit, 0.0), (I::Full, 0.0)])])
            };
            vec![top, bottom]
        }
        Layout::Islands => {
            let file =p("file", PillKind::HaloFile, 0.0, vec![s(&[(I::Open, 0.0), (I::Divider, 0.0), (I::Delete, 470.0), (I::Copy, 520.0), (I::Rotate, 440.0), (I::More, 0.0)])]);
            let name = p("name", PillKind::HaloName, 840.0, vec![s(&[(I::Title, 0.0)])]);
            let window = p("window", PillKind::HaloWindow, 0.0, vec![s(&[(I::Mini, 0.0), (I::OpenWith, 500.0), (I::Divider, 0.0), (I::Minimize, 0.0), (I::Maximize, 0.0), (I::Close, 0.0)])]);
            let bottom = if av {
                // time row | left | middle | right
                p("video", PillKind::HaloVideo, 0.0, vec![s(&[(I::Time, 0.0), (I::Seek, 0.0), (I::Duration, 0.0)]), s(&[(I::Mute, 0.0), (I::Volume, 700.0), (I::Repeat, 520.0)]), s(&[(I::SkipBack, 0.0), (I::Play, 0.0), (I::SkipFwd, 0.0)]), s(&[(I::Speed, 470.0), (I::VideoMore, 0.0), (I::Full, 0.0)])])
            } else {
                // no big centre button on photos (28 Nov: Slideshow is in "..." and F5)
                p("photo", PillKind::HaloPhoto, 0.0, vec![s(&[(I::Grid, 540.0), (I::Info, 0.0), (I::Facts, 860.0), (I::Divider, 0.0), (I::ZoomOut, 580.0), (I::ZoomSlider, 720.0), (I::ZoomIn, 580.0), (I::ZoomPct, 0.0), (I::Fit, 500.0), (I::Full, 0.0)])])
            };
            vec![file, name, window, bottom]
        }
        Layout::Ink => {
            let top = p("top", PillKind::InkTop, 0.0, vec![s(&[(I::Title, 0.0), (I::Gap, 0.0), (I::Facts, 760.0), (I::Flex, 0.0), (I::ShowFolder, 540.0), (I::Delete, 450.0), (I::Copy, 500.0), (I::Rotate, 420.0), (I::More, 0.0), (I::Divider, 0.0), (I::Mini, 0.0), (I::Minimize, 0.0), (I::Maximize, 0.0), (I::Close, 0.0)])]);
            // the disc | the capsule (the corner counter and the position line are look settings, not buttons)
            let bottom = if av {
                p("video", PillKind::InkBottom, 0.0, vec![s(&[(I::Play, 0.0)]), s(&[(I::SkipBack, 0.0), (I::SkipFwd, 0.0), (I::Mute, 0.0), (I::Repeat, 520.0), (I::Speed, 560.0), (I::VideoMore, 0.0), (I::Full, 0.0)])])
            } else {
                p("photo", PillKind::InkBottom, 0.0, vec![s(&[]), s(&[(I::Grid, 480.0), (I::Slideshow, 0.0), (I::Info, 0.0), (I::Divider, 0.0), (I::ZoomOut, 620.0), (I::ZoomPct, 0.0), (I::ZoomIn, 620.0), (I::Fit, 0.0), (I::Full, 0.0)])])
            };
            vec![top, bottom]
        }
    };
    arrows(&mut v);
    if av {
        v.push(p("hold", PillKind::Hold, 0.0, vec![s(&[(I::HoldSpeed, 0.0)])]));
    }
    v
}

/// The settings lines' name for a set of bars (bar.<name>.<pill>=; named after the first look that had them).
pub fn look_key(t: &Theme) -> &'static str {
    match t.layout {
        Layout::Islands => "halo",
        Layout::Ink => "ink",
        Layout::Classic if t.photo_bar_full => "classic",
        Layout::Classic => "neutral",
    }
}

/// The pills of a look with the settings' own lines put over the designed ones (`bar.<look>.<pill>=`).
pub fn pills(s: &Settings, t: &Theme, av: bool, mini: bool) -> Vec<Pill> {
    let mut v = default_pills(t, av, mini);
    // the mini player's speaker (Settings > Videos and songs), first in its pill
    if mini && av && s.mini_volume {
        if let Some(sec) = v.iter_mut().find(|p| p.id == "mini").and_then(|p| p.sections.first_mut()) {
            sec.insert(0, (Item::Mute, 0.0));
        }
    }
    // 1.x's hide= (buttons switched off in 1.x's Settings > Buttons): honoured on every pill that has no line of its own
    let hidden: Vec<&str> = s.line("hide").map(|l| l.split(',').map(|x| x.trim()).filter(|x| !x.is_empty()).collect()).unwrap_or_default();
    let hide_items: Vec<Item> = hidden.iter().flat_map(|h| super::baredit::hide_items(h).iter().copied()).collect();
    let no_arrows = hidden.contains(&"Arrows") || s.line("arrows") == Some("0");
    for p in v.iter_mut() {
        let Some(line) = s.line(&format!("bar.{}.{}", look_key(t), p.id)) else {
            if !mini {
                if !hide_items.is_empty() {
                    for sec in p.sections.iter_mut() {
                        sec.retain(|(i, _)| !hide_items.contains(i));
                    }
                }
                if no_arrows && matches!(p.kind, PillKind::Arrow(_)) {
                    p.on = false;
                }
            }
            continue;
        };
        let line = line.trim();
        if line == "off" {
            p.on = false;
            continue;
        }
        let mut secs: Vec<Vec<(Item, f32)>> = line
            .split('|')
            .map(|sec| {
                sec.split(',')
                    .filter_map(|x| {
                        let x = x.trim();
                        let (id, w) = x.split_once('@').map(|(a, b)| (a, b.parse::<f32>().unwrap_or(0.0))).unwrap_or((x, f32::NAN));
                        let it = Item::from_id(id)?;
                        // no width given: the designed one for that item, if it had one
                        let w = if w.is_nan() { p.sections.iter().flatten().find(|(i, _)| *i == it).map(|(_, w)| *w).unwrap_or(0.0) } else { w };
                        Some((it, w))
                    })
                    .collect()
            })
            .collect();
        // a pill keeps its number of sections (the container is laid out by them)
        secs.resize_with(p.sections.len().max(1), Vec::new);
        secs.truncate(p.sections.len().max(1));
        // 1.x's bottom bar is one bar for photos and videos; a video shows it without the zoom buttons (the design)
        if p.kind == PillKind::ClassicBottom && av {
            for sec in secs.iter_mut() {
                sec.retain(|(i, _)| !matches!(i, Item::Fit | Item::ZoomPct | Item::ZoomOut | Item::ZoomSlider | Item::ZoomIn));
            }
        }
        p.sections = secs;
    }
    // the mini player button never steps aside for room (the user, 27 Dec 2026), whatever an own line says
    let old = util::flag("--mini-btn-old");
    for (it, w) in v.iter_mut().flat_map(|p| p.sections.iter_mut().flatten()).filter(|(i, _)| *i == Item::Mini) {
        *w = if old && !mini { 660.0 } else { 0.0 };
        let _ = it;
    }
    v
}

/// Buttons of the top bars that step aside when the row is too full, the first to go first (`Viewer::fit_top`).
/// Never: the mini player, "..." and the window's own buttons.
fn goes(i: Item) -> Option<u8> {
    Some(match i {
        I::Mini | I::More | I::Minimize | I::Maximize | I::Close | I::Title | I::Divider | I::Gap | I::Flex => return None,
        I::Facts => 0,
        I::OpenWith => 1,
        I::ShowFolder => 2,
        I::Rotate => 4,
        I::Copy => 5,
        I::Delete => 6,
        I::Full => 7,
        I::Info => 8,
        I::Open => 9,
        _ => 3,
    })
}

/// Pieces of the bottom bars that step aside when their bar is too full, the first to go first (`Viewer::fit_low`).
/// Never: Play, "...", the time and its line.
fn goes_low(i: Item) -> Option<u8> {
    Some(match i {
        I::Play | I::More | I::VideoMore | I::Time | I::Seek | I::Duration | I::Divider | I::Gap | I::Flex | I::Title | I::HoldSpeed | I::Mini => return None,
        I::Volume => 0,
        I::ZoomSlider => 1,
        I::Facts => 2,
        I::Speed => 4,
        I::Repeat => 5,
        I::ZoomIn | I::ZoomOut => 6,
        I::Fit | I::ZoomPct => 7,
        I::SkipBack | I::SkipFwd => 10,
        I::Mute => 11,
        I::Info => 12,
        I::Full => 13,
        _ => 3,
    })
}
/// The track button and the subtitles button go between those (they come with the speaker and with Repeat).
const LOW_TRACKS: u8 = 8;
const LOW_SUBS: u8 = 9;

impl Viewer {
    /// What the bottom bars' room depends on besides the window: (the file has subtitles, more than one sound track).
    pub(super) fn low_now(&self) -> (bool, bool) {
        (self.has_subs(), self.vid.sources.lock().unwrap().len() >= 2)
    }

    /// What must give way in the bottom bars so that everything stays inside them, with the same margin left and right and
    /// Play in the middle (29 Dec 2026, the user: Full screen lay on the bar's edge. Its half of the bar was 10 too narrow
    /// for speed, "..." and Full screen, and what doesn't fit ran out on the right). Worked out from the real widths: first
    /// Halo's groups come closer together, only then buttons go, into the "..." menu. Buttons shown now are not changed.
    pub(super) fn fit_low(&mut self, ui: &mut Ui) -> Vec<Id> {
        self.ch.low_sig = self.low_now();
        let mut put = Vec::new();
        if self.vid.mini {
            return put;
        }
        let w = ui.w;
        let (subs, tracks) = self.ch.low_sig;
        let pills: Vec<(PillKind, Id, Vec<Id>, Vec<(Id, Item)>)> = self.ch.pills.iter().filter(|p| ui.alive(p.root)).map(|p| (p.kind, p.root, p.parents.clone(), p.items.clone())).collect();
        for (kind, root, parents, items) in pills {
            if !matches!(kind, PillKind::ClassicBottom | PillKind::NeutralPhoto | PillKind::NeutralVideo | PillKind::HaloPhoto | PillKind::HaloVideo | PillKind::InkBottom) {
                continue;
            }
            // as it would stand with nothing put away
            let mut kept: Vec<(Id, bool)> = Vec::new();
            let mut can: Vec<(u8, Id)> = Vec::new();
            let extra = [(self.ch.vsubs, subs, LOW_SUBS), (self.ch.vtracks, tracks, LOW_TRACKS)];
            let extra: Vec<(Id, bool, u8)> = extra.into_iter().filter_map(|(b, on, g)| b.filter(|&b| ui.alive(b) && ui.inside(b, root)).map(|b| (b, on, g))).collect();
            let all = items.iter().map(|&(id, it)| (id, goes_low(it))).map(|(id, g)| {
                let min = self.ch.narrow.iter().find(|n| n.0 == id).map(|n| n.1).unwrap_or(0.0);
                (id, w >= min, g)
            }).chain(extra.iter().map(|&(b, on, g)| (b, on, Some(g)))).collect::<Vec<_>>();
            for (id, on, g) in all {
                if !ui.alive(id) {
                    continue;
                }
                kept.push((id, ui.n(id).shown));
                ui.nm(id).shown = on;
                if let (true, Some(g)) = (on, g) {
                    can.push((g, id));
                }
            }
            can.sort_by_key(|c| c.0);
            // (the time's line gives up room down to this; a photo's facts end in "...")
            let content = |ui: &mut Ui, row: Id| -> f32 {
                let kids: Vec<Id> = ui.n(row).children.iter().copied().filter(|&k| ui.n(k).shown && ui.n(k).style.abs.is_none()).collect();
                let gap = ui.n(row).style.gap * kids.len().saturating_sub(1) as f32;
                gap + kids.iter().map(|&k| match (&ui.n(k).kind, ui.n(k).style.w) {
                    (Kind::Slider { .. }, Size::Fill(_)) => 90.0,
                    (Kind::Label { .. }, Size::Auto) if Some(k) == self.ch.facts => ui.measure(k, f32::INFINITY, f32::INFINITY).0.min(120.0),
                    _ => ui.measure(k, f32::INFINITY, f32::INFINITY).0,
                }).sum::<f32>()
            };
            // the three groups of a bar with a middle: (left, middle, right)
            let three = match kind {
                PillKind::HaloVideo if parents.len() == 4 => Some((parents[1], parents[2], parents[3])),
                PillKind::ClassicBottom if parents.len() == 3 => Some((parents[0], parents[1], parents[2])),
                _ => None,
            };
            // Halo's video bar: from its own spacing (0) to close together (1)
            let tight = |ui: &mut Ui, k: f32| {
                if let (PillKind::HaloVideo, Some((l, m, r))) = (kind, three) {
                    let side = (22.0 - 12.0 * k).round();
                    for (n, gap, pad) in [(l, 2.0 - 2.0 * k, None), (r, 2.0 - 2.0 * k, None), (m, 14.0 - 10.0 * k, None), (root, 0.0, Some(side)), (parents[0], 10.0, Some(22.0 - side))] {
                        let st = &mut ui.nm(n).style;
                        let was = (st.gap, st.pad);
                        if let Some(p) = pad {
                            // (the time's row keeps its distance from the round corners)
                            st.pad[0] = p;
                            st.pad[2] = p;
                        } else {
                            st.gap = gap;
                        }
                        if (st.gap, st.pad) != was {
                            ui.layout_dirty = true;
                        }
                    }
                }
            };
            // how much too wide it is, and which group is the one too wide
            let over = |ui: &mut Ui| -> (f32, Option<Id>) {
                let pad = ui.n(root).style.pad;
                if let Some((l, m, r)) = three {
                    let bar = match ui.n(root).style.w {
                        Size::Px(v) => v,
                        _ => w,
                    };
                    let (lw, mw, rw) = (content(ui, l), content(ui, m), content(ui, r));
                    (2.0 * lw.max(rw) + mw - (bar - pad[0] - pad[2]), Some(if lw >= rw { l } else { r }))
                } else if kind == PillKind::NeutralVideo {
                    let bar = if let Size::Px(v) = ui.n(root).style.w { v } else { w };
                    (content(ui, root) - (bar - pad[0] - pad[2]), None)
                } else if kind == PillKind::InkBottom {
                    // the disc and the capsule, 28 from both sides
                    let row = parents.iter().filter_map(|&p| ui.n(p).parent).find(|&p| p != root).or(parents.first().copied());
                    (row.map(|r| ui.measure(r, f32::INFINITY, f32::INFINITY).0).unwrap_or(0.0) + 56.0 - w, None)
                } else {
                    let shown = std::mem::replace(&mut ui.nm(root).shown, true);
                    let need = ui.measure(root, f32::INFINITY, f32::INFINITY).0;
                    ui.nm(root).shown = shown;
                    (need + 28.0 - w, None)
                }
            };
            tight(ui, 0.0);
            let (mut o, mut side) = over(ui);
            if o > 0.0 && kind == PillKind::HaloVideo {
                tight(ui, 1.0);
                let least = over(ui).0;
                // as close as it needs, no closer
                let k = if least >= 0.0 { 1.0 } else { (o / (o - least)).min(1.0) };
                tight(ui, k);
                (o, side) = over(ui);
                if o > 0.0 {
                    tight(ui, 1.0);
                    (o, side) = over(ui);
                }
            }
            while o > 0.0 {
                let Some(i) = can.iter().position(|c| side.is_none_or(|s| ui.inside(c.1, s))) else { break };
                let (_, id) = can.remove(i);
                ui.nm(id).shown = false;
                put.push(id);
                (o, side) = over(ui);
            }
            // Ink's big counter at the left gives way to buttons that reach it (a bar the user filled)
            if let (PillKind::InkBottom, Some(crow)) = (kind, self.ch.counter_row.filter(|&r| ui.alive(r))) {
                // (`over`: the row, 28 on both sides; the counter stands 30 from the left, and keeps 20 for longer times)
                let was = std::mem::replace(&mut ui.nm(crow).shown, true);
                let need = ui.measure(crow, f32::INFINITY, f32::INFINITY).0;
                ui.nm(crow).shown = was;
                if o + need + 22.0 > 0.0 {
                    put.push(crow);
                }
            }
            for (id, on) in kept {
                ui.nm(id).shown = on;
            }
        }
        put
    }

    /// What must give way at the top so that everything left fits side by side: (the words on "Open" / "Open with" go, the
    /// buttons put away). The file name has given up its room before that (Neutral's and Ink's shrink in their row,
    /// Halo's pill: `fit_name`). Nothing on screen is changed here.
    pub(super) fn fit_top(&self, ui: &mut Ui) -> (bool, Vec<Id>) {
        if util::flag("--mini-btn-old") || self.vid.mini || self.chrome_off() {
            return (false, Vec::new());
        }
        let w = ui.w;
        let tops: Vec<&super::PillNodes> = self.ch.pills.iter().filter(|p| matches!(p.kind, PillKind::NeutralTop | PillKind::InkTop | PillKind::HaloFile | PillKind::HaloWindow) && ui.alive(p.root)).collect();
        let th = ui.theme.clone();
        // (pieces the user moved away stand alone)
        let apart = tops.iter().any(|p| super::baredit::movable(p.kind) && self.bar_place(&th, p.id).is_some());
        let mut kept: Vec<(Id, bool)> = Vec::new();
        let mut can: Vec<(u8, usize, Id)> = Vec::new();
        let mut name = false;
        for (k, p) in tops.iter().enumerate() {
            for &(id, it) in &p.items {
                if !ui.alive(id) {
                    continue;
                }
                let min = self.ch.narrow.iter().find(|(n, _)| *n == id).map(|n| n.1).unwrap_or(0.0);
                kept.push((id, ui.n(id).shown));
                let on = w >= min && it != I::Title;
                name |= it == I::Title && w >= min;
                ui.nm(id).shown = on;
                if let (true, Some(g)) = (on, goes(it)) {
                    can.push((g, k, id));
                }
            }
        }
        can.sort_by_key(|c| c.0);
        let words = |ui: &mut Ui, on: bool| {
            for (id, l, wide, alone, min) in &self.ch.labels {
                if let Kind::Button { label, icon, .. } = &mut ui.nm(*id).kind {
                    let on = on && w >= *min;
                    *label = if on { l.clone() } else { String::new() };
                    *icon = Some(if on { *wide } else { *alone });
                }
            }
        };
        let was: Vec<(Id, String, Option<char>)> = self.ch.labels.iter().filter_map(|l| if let Kind::Button { label, icon, .. } = &ui.n(l.0).kind { Some((l.0, label.clone(), *icon)) } else { None }).collect();
        // how much too wide each pill is (Halo's two share the row, unless one was moved)
        let over = |ui: &mut Ui| -> Vec<f32> {
            let need: Vec<f32> = tops.iter().map(|p| {
                let row = if p.kind == PillKind::InkTop { p.parents[0] } else { p.root };
                let shown = std::mem::replace(&mut ui.nm(row).shown, true);
                let n = ui.measure(row, f32::INFINITY, f32::INFINITY).0;
                ui.nm(row).shown = shown;
                n
            }).collect();
            let islands = tops.first().is_some_and(|p| super::baredit::movable(p.kind));
            if !islands {
                need.iter().map(|n| n + if name { 60.0 } else { 0.0 } - w).collect()
            } else if apart {
                need.iter().map(|n| n + 28.0 - w).collect()
            } else {
                vec![need.iter().sum::<f32>() + 40.0 - w; need.len()]
            }
        };
        words(ui, true);
        let mut plain = false;
        let mut put = Vec::new();
        let mut o = over(ui);
        if o.iter().any(|x| *x > 0.0) && was.iter().any(|x| tops.iter().any(|p| p.items.iter().any(|i| i.0 == x.0))) {
            words(ui, false);
            plain = true;
            o = over(ui);
        }
        for (_, k, id) in can {
            if !o.iter().any(|x| *x > 0.0) {
                break;
            }
            if o[k] > 0.0 {
                ui.nm(id).shown = false;
                put.push(id);
                o = over(ui);
            }
        }
        for (id, on) in kept {
            ui.nm(id).shown = on;
        }
        for (id, l, i) in was {
            if let Kind::Button { label, icon, .. } = &mut ui.nm(id).kind {
                *label = l;
                *icon = i;
            }
        }
        (plain, put)
    }
    /// Tests: how far Play is from the middle of Halo's video bar (0 in looks without a middle).
    pub fn t_bar_mid(&self, ui: &mut Ui) -> f32 {
        if ui.layout_dirty {
            ui.layout();
        }
        let p = self.ch.pills.iter().find(|p| p.kind == PillKind::HaloVideo && ui.alive(p.root));
        p.and_then(|p| p.items.iter().find(|i| i.1 == I::Play).map(|i| ui.n(i.0).rect.cx() - ui.n(p.root).rect.cx())).unwrap_or(0.0)
    }
    /// Tests: what is wrong with the row at the top (`minibtn` in vtest_two.rs).
    pub fn t_top_row(&self, ui: &mut Ui) -> (Option<(bool, bool)>, Vec<String>, String) {
        let mut bad = Vec::new();
        let mut names = Vec::new();
        let mut mini = None;
        let tops: Vec<(PillKind, Id, Vec<(Id, Item)>)> = self.ch.pills.iter().filter(|p| matches!(p.kind, PillKind::NeutralTop | PillKind::InkTop | PillKind::HaloFile | PillKind::HaloName | PillKind::HaloWindow) && ui.alive(p.root) && ui.n(p.root).shown).map(|p| (p.kind, p.root, p.items.clone())).collect();
        let mut all: Vec<(f32, f32, String)> = Vec::new();
        for (kind, root, items) in &tops {
            if matches!(kind, PillKind::HaloFile | PillKind::HaloName | PillKind::HaloWindow) {
                let r = ui.n(*root).rect;
                all.push((r.x, r.x + r.w, format!("{kind:?}")));
            }
        }
        let halo = !all.is_empty();
        let mut inner: Vec<(f32, f32, String)> = Vec::new();
        for (_, _, items) in &tops {
            for &(id, it) in items {
                if !ui.alive(id) || !ui.n(id).shown || matches!(it, I::Gap | I::Flex | I::Divider) {
                    continue;
                }
                let r = ui.n(id).rect;
                if it == I::Mini {
                    mini = Some((ui.n(id).enabled, r.w >= 24.0 && r.h >= 24.0));
                }
                if it != I::Title && it != I::Facts {
                    let need = ui.measure(id, f32::INFINITY, f32::INFINITY).0;
                    if r.w < need - 0.6 {
                        bad.push(format!("{} is cut off ({:.0} of {need:.0})", it.id(), r.w));
                    }
                }
                if it != I::Title || r.w > 0.5 {
                    names.push(it.id().to_string());
                    inner.push((r.x, r.x + r.w, it.id().to_string()));
                }
            }
        }
        for want in ["minimize", "maximize", "close"] {
            if !self.fullscreen && !names.iter().any(|n| n == want) {
                bad.push(format!("no {want}"));
            }
        }
        for v in [&mut all, &mut inner] {
            v.sort_by(|a, b| a.0.total_cmp(&b.0));
            for k in v.windows(2) {
                if k[1].0 < k[0].1 - 0.6 {
                    bad.push(format!("{} lies over {}", k[1].2, k[0].2));
                }
            }
            if let (Some(a), Some(b)) = (v.first(), v.last()) {
                if a.0 < -0.6 || b.1 > ui.w + 0.6 {
                    bad.push(format!("{} .. {} runs out of the window", a.2, b.2));
                }
            }
        }
        let _ = halo;
        (mini, bad, names.join(","))
    }
}

impl Viewer {
    /// The Full screen button, its tip and its menu rows: in full screen they say how to leave it (as in 1.x).
    pub(super) fn full_icon(&self) -> char {
        if self.fullscreen { I_LEAVE_FULL } else { I_FULL }
    }
    pub(super) fn full_name(&self) -> &'static str {
        if self.fullscreen { fvlang::t("menu.leaveFull") } else { fvlang::t("action.fullscreen") }
    }

    /// Builds the look's bars from its pills.
    pub(super) fn build_bars(&mut self, ui: &mut Ui) {
        let lay = ui.theme.layout;
        let av = self.is_av();
        let mini = self.vid.mini;
        self.ch.small = mini || ui.w < 560.0 || ui.h < 330.0;
        let th = ui.theme.clone();
        // a video dims slightly while the controls show (1.x's dim=, on by default): under every bar
        if self.s.dim && self.cur.as_ref().and_then(|p| files::media_of(p)) == Some(Media::Video) && self.failed_card.is_none() {
            let sc = ui.add(ui.root, Kind::Panel { fill: Fill::Scrim, radius: 0.0, edge: false, shadow: false }, Style::stack().abs(Align::Stretch, Align::Stretch, 0.0, 0.0));
            self.layer(ui, sc, 0.0, true);
            self.ch.file_only.push(sc);
        }
        if lay == Layout::Classic && !mini && th.bar_shade {
            for top in [true, false] {
                let see = if top { th.top_bar.a < 0.35 } else { th.bottom_bar.a < 0.35 };
                if !see {
                    continue;
                }
                // the bottom one also covers a floating video bar
                let h = if top { 128.0 } else if av { 210.0 } else { 150.0 };
                let s = ui.add(ui.root, Kind::Panel { fill: Fill::Shade(top), radius: 0.0, edge: false, shadow: false }, Style::leaf().h(Size::Px(h)).abs(Align::Stretch, if top { Align::Start } else { Align::End }, 0.0, 0.0));
                ui.set_name(s, "", "");
                self.layer(ui, s, 0.0, true);
                self.ch.file_only.push(s);
            }
        }
        for mut p in pills(&self.s, &th, av, mini) {
            if !p.on {
                continue;
            }
            // dividers left alone by buttons that were taken off: none at a group's start or end, never two in a row
            for sec in p.sections.iter_mut() {
                let mut out: Vec<(Item, f32)> = Vec::new();
                for &(it, w) in sec.iter() {
                    if it == Item::Divider && out.iter().rev().find(|(i, _)| !matches!(i, Item::Gap)).map(|(i, _)| *i == Item::Divider || *i == Item::Flex).unwrap_or(true) {
                        continue;
                    }
                    out.push((it, w));
                }
                while out.last().map(|(i, _)| matches!(i, Item::Divider | Item::Gap)).unwrap_or(false) {
                    out.pop();
                }
                *sec = out;
            }
            // a pill with nothing left in it is not drawn (an empty glass box)
            if !mini && p.sections.iter().flatten().all(|(i, _)| !super::baredit::listable(*i)) {
                continue;
            }
            let (root, parents) = self.make_pill(ui, &p);
            let home = ui.n(root).style.abs;
            // where the user put it (the edit mode): floating pills only
            if let (true, Some(at)) = (super::baredit::movable(p.kind), self.bar_place(&th, p.id)) {
                ui.nm(root).style.abs = Some(Abs { h: at.h, v: at.v, x: at.x, y: at.y, x2: 0.0, y2: 0.0 });
            }
            if p.min_w > 0.0 {
                self.ch.narrow.push((root, p.min_w));
            }
            let mut made: Vec<(Id, Item)> = Vec::new();
            for (k, sec) in p.sections.iter().enumerate() {
                let Some(&parent) = parents.get(k) else { continue };
                for &(it, w) in sec {
                    if let Some(id) = self.make_item(ui, parent, it, p.kind) {
                        // (a top bar's buttons can all be put away: `fit_top`)
                        let top = matches!(p.kind, PillKind::NeutralTop | PillKind::InkTop | PillKind::HaloFile | PillKind::HaloWindow) && goes(it).is_some() && self.ch.acts.contains_key(&id);
                        let low = goes_low(it).is_some() && matches!(p.kind, PillKind::ClassicBottom | PillKind::NeutralPhoto | PillKind::NeutralVideo | PillKind::HaloPhoto | PillKind::HaloVideo | PillKind::InkBottom);
                        if w > 0.0 || top || low {
                            self.ch.narrow.push((id, w));
                        }
                        made.push((id, it));
                    }
                }
            }
            self.ch.pills.push(super::PillNodes { id: p.id, kind: p.kind, root, parents, items: made, home });
        }
        // the thumbnail strip (Settings > Viewing): a band above the bottom controls, part of the fading chrome
        self.build_strip(ui);
        // the play / pause button in the middle of a video (1.x; Settings > Videos: Show / Only when paused / Hide), in
        // the look's own main-button style; 0.7 as big in a small viewing area (1.x: under 560 x 330, the mini player)
        let video = self.cur.as_ref().and_then(|p| files::media_of(p)) == Some(Media::Video);
        if video && self.s.center_play != 2 && self.failed_card.is_none() {
            let look = match ui.theme.layout {
                Layout::Ink => BtnLook::Disc,
                Layout::Islands if ui.theme.main_btn != MainBtn::Glass => BtnLook::Halo,
                _ => BtnLook::Orb,
            };
            let d = if self.ch.small { 50.0 } else { 72.0 };
            let holder = ui.add(ui.root, Kind::Spacer, Style::leaf().w(Size::Px(d)).h(Size::Px(d)).abs(Align::Center, Align::Center, 0.0, 0.0));
            let playing = self.vid.player.as_ref().map(|p| p.playing()).unwrap_or(self.s.autoplay);
            let b = ui.add(holder, Kind::Button { label: String::new(), icon: Some(if playing { I_PAUSE } else { I_PLAY }), look, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(d)).h(Size::Px(d)));
            ui.set_name(b, if playing { fvlang::t("menu.pause") } else { fvlang::t("menu.play") }, &self.tipk(fvlang::t("bar.playPauseTip"), "play"));
            self.reg(b, A::Play);
            // (room for Halo's glow all round: it reaches 80 x size/64 past the button; with 30 it was cut into a square)
            self.layer(ui, holder, 100.0, true);
            self.ch.file_only.push(holder);
            self.ch.mid_play = Some(b);
            if self.s.center_play == 1 && playing {
                ui.show(b, false);
            }
            self.place_mid_play(ui);
        }
        // look parts that are settings, not buttons: Ink's position line; the mini player's place line. For a video or
        // a song it is the time bar (`edge_seek`): Ink's bars have no other, nor has any mini player.
        ui.edge = None;
        if av && (mini || lay == Layout::Ink) {
            let rest = if mini {
                // (`--no-mini-line`: the real-screen recording judges the picture's own bottom edge, which the line covers)
                if util::flag("--no-mini-line") { 0.0 } else { 3.0 }
            } else if self.s.edge_line < 2 {
                4.0
            } else {
                0.0
            };
            let band = if mini { 18.0 } else { 24.0 };
            let sl = ui.add(ui.root, Kind::Slider { value: 0.0, min: 0.0, max: 1000.0, step: 0.0, shown: Anim::new(0.0), drag: false, thumb: Anim::new(0.0) }, Style::leaf().h(Size::Px(band)).abs(Align::Stretch, Align::End, 0.0, 0.0));
            ui.set_name(sl, fvlang::t("item.time"), "");
            // (room above the band for the thumb's time)
            self.layer(ui, sl, 40.0, !mini && self.s.edge_line == 1);
            self.ch.file_only.push(sl);
            self.ch.vseek = Some(sl);
            ui.edge = Some((sl, rest, String::new()));
        } else if lay == Layout::Ink && !mini && self.s.edge_line < 2 {
            let pr = ui.add(ui.root, Kind::Progress { value: Some(0.0), shown: Anim::new(0.0), segments: 0 }, Style::leaf().h(Size::Px(4.0)).abs(Align::Stretch, Align::End, 0.0, 0.0));
            ui.set_name(pr, if av { fvlang::t("name.posVideo") } else { fvlang::t("name.posFolder") }, "");
            self.layer(ui, pr, 0.0, self.s.edge_line == 1);
            self.ch.file_only.push(pr);
            self.ch.progress = Some(pr);
        }
        if mini && !av && !util::flag("--no-mini-line") {
            let pr = ui.add(ui.root, Kind::Progress { value: Some(0.0), shown: Anim::new(0.0), segments: 0 }, Style::leaf().h(Size::Px(3.0)).abs(Align::Stretch, Align::End, 0.0, 0.0));
            ui.set_name(pr, fvlang::t("info.position"), "");
            self.layer(ui, pr, 0.0, true);
            self.ch.progress = if av { Some(pr) } else { None };
            if !av {
                ui.show(pr, false);
            }
        }
    }

    /// A pill's container: (its layer root, the parent of each section).
    fn make_pill(&mut self, ui: &mut Ui, p: &Pill) -> (Id, Vec<Id>) {
        let root = ui.root;
        let panel = |ui: &mut Ui, fill: Fill, radius: f32, edge: bool, shadow: bool, st: Style| ui.add(root, Kind::Panel { fill, radius, edge, shadow }, st);
        match p.kind {
            PillKind::NeutralTop => {
                // Neutral: frosted; 1.x's looks: their top bar colour (a fading shade when their bars float)
                let fill = if ui.theme.photo_bar_full { Fill::Bar(true) } else { Fill::GlassBar(true) };
                let top = panel(ui, fill, 0.0, false, false, Style::row().h(Size::Px(48.0)).pad(4.0, 0.0, 0.0, 0.0).gap(2.0).align(Align::Center).abs(Align::Stretch, Align::Start, 0.0, 0.0));
                ui.nm(top).drag = true;
                ui.set_name(top, fvlang::t("pill.top"), "");
                self.layer(ui, top, 0.0, true);
                self.ch.top = top;
                (top, vec![top])
            }
            PillKind::ClassicBottom => {
                // left: slideshow, all files, facts | middle: Info | right: zoom, full screen
                let b = panel(ui, Fill::Bar(false), 0.0, false, false, Style::row().h(Size::Px(48.0)).pad(8.0, 0.0, 8.0, 0.0).gap(0.0).align(Align::Center).abs(Align::Stretch, Align::End, 0.0, 0.0));
                ui.set_name(b, fvlang::t("pill.bottom"), "");
                self.layer(ui, b, 0.0, true);
                self.ch.file_only.push(b);
                if !self.is_av() {
                    self.ch.bottom = b;
                }
                let left = ui.add(b, Kind::Spacer, Style::row().w(Size::Fill(1.0)).gap(2.0).align(Align::Center));
                let mid = ui.add(b, Kind::Spacer, Style::row().gap(2.0).align(Align::Center));
                let right = ui.add(b, Kind::Spacer, Style::row().w(Size::Fill(1.0)).gap(2.0).align(Align::Center).justify(Align::End));
                (b, vec![left, mid, right])
            }
            PillKind::NeutralPhoto => {
                let rf = ui.theme.r_float.min(28.0);
                let b = panel(ui, Fill::GlassBar(false), rf, true, true, Style::row().h(Size::Px(56.0)).pad(10.0, 8.0, 10.0, 8.0).gap(4.0).align(Align::Center).abs(Align::Center, Align::End, 0.0, 24.0));
                ui.set_name(b, fvlang::t("pill.photo"), "");
                self.layer(ui, b, 32.0, true);
                self.ch.file_only.push(b);
                self.ch.bottom = b;
                (b, vec![b])
            }
            PillKind::NeutralVideo => {
                // over a full-width bottom bar (1.x's looks): 1.x's floating video bar, slimmer, above that bar
                let full = ui.theme.photo_bar_full;
                let (h, rf) = if full { (44.0, ui.theme.r_float.min(22.0)) } else { (56.0, ui.theme.r_float.min(28.0)) };
                let w = (ui.w - 48.0).min(if full { 760.0 } else { 900.0 }).max(320.0);
                let b = panel(ui, Fill::GlassBar(false), rf, true, true, Style::row().w(Size::Px(w)).h(Size::Px(h)).pad(if full { 6.0 } else { 10.0 }, 2.0, if full { 6.0 } else { 10.0 }, 2.0).gap(4.0).align(Align::Center).abs(Align::Center, Align::End, 0.0, if full { 58.0 } else { 24.0 }));
                ui.set_name(b, fvlang::t("pill.video"), "");
                self.layer(ui, b, 32.0, true);
                self.ch.file_only.push(b);
                self.ch.vbar = Some(b);
                self.ch.bottom = b;
                (b, vec![b])
            }
            PillKind::HaloFile | PillKind::HaloWindow => {
                let left = p.kind == PillKind::HaloFile;
                let b = panel(ui, Fill::GlassBar(true), 22.0, true, true, Style::row().h(Size::Px(44.0)).pad(4.0, 0.0, 4.0, 0.0).gap(2.0).align(Align::Center).abs(if left { Align::Start } else { Align::End }, Align::Start, 14.0, 12.0));
                ui.set_name(b, if left { fvlang::t("pill.fileBar") } else { fvlang::t("pill.windowBar") }, "");
                self.layer(ui, b, 30.0, true);
                if left {
                    self.ch.top = b;
                } else {
                    self.ch.win_pill = Some(b);
                }
                (b, vec![b])
            }
            PillKind::HaloName => {
                let b = panel(ui, Fill::GlassBar(true), 18.0, true, true, Style::row().h(Size::Px(36.0)).pad(18.0, 0.0, 18.0, 0.0).align(Align::Center).abs(Align::Center, Align::Start, 0.0, 16.0));
                ui.nm(b).drag = true;
                self.layer(ui, b, 30.0, true);
                self.ch.file_only.push(b);
                self.ch.name_pill = Some(b);
                (b, vec![b])
            }
            PillKind::HaloPhoto => {
                // compact: 52 high now that photos have no big centre button
                let b = panel(ui, Fill::GlassBar(false), 26.0, true, true, Style::row().h(Size::Px(52.0)).pad(10.0, 6.0, 10.0, 6.0).gap(4.0).align(Align::Center).abs(Align::Center, Align::End, 0.0, 16.0));
                ui.set_name(b, fvlang::t("pill.photo"), "");
                self.layer(ui, b, 40.0, true);
                self.ch.file_only.push(b);
                self.ch.bottom = b;
                (b, vec![b])
            }
            PillKind::HaloVideo => {
                // compact (the user: the bar took too much of the picture): 640 wide at most, 86 high
                let w = (ui.w - 28.0).min(640.0).max(300.0);
                let bar = panel(ui, Fill::GlassBar(false), 34.0, true, true, Style::col().w(Size::Px(w)).h(Size::Px(86.0)).pad(22.0, 6.0, 22.0, 6.0).gap(0.0).abs(Align::Center, Align::End, 0.0, 16.0));
                ui.set_name(bar, fvlang::t("pill.video"), "");
                self.layer(ui, bar, 80.0, true);
                self.ch.file_only.push(bar);
                self.ch.vbar = Some(bar);
                self.ch.bottom = bar;
                let r1 = ui.add(bar, Kind::Spacer, Style::row().w(Size::Fill(1.0)).h(Size::Px(24.0)).gap(10.0).align(Align::Center));
                let r2 = ui.add(bar, Kind::Spacer, Style::row().w(Size::Fill(1.0)).h(Size::Fill(1.0)).align(Align::Center));
                let left = ui.add(r2, Kind::Spacer, Style::row().w(Size::Fill(1.0)).gap(2.0).align(Align::Center));
                let mid = ui.add(r2, Kind::Spacer, Style::row().gap(14.0).align(Align::Center));
                let right = ui.add(r2, Kind::Spacer, Style::row().w(Size::Fill(1.0)).gap(2.0).align(Align::Center).justify(Align::End));
                (bar, vec![r1, left, mid, right])
            }
            PillKind::InkTop => {
                let top = panel(ui, Fill::ScrimTop, 0.0, false, false, Style::col().h(Size::Px(150.0)).abs(Align::Stretch, Align::Start, 0.0, 0.0));
                ui.set_name(top, fvlang::t("pill.top"), "");
                self.layer(ui, top, 0.0, true);
                let row = ui.add(top, Kind::Spacer, Style::row().h(Size::Px(56.0)).w(Size::Fill(1.0)).pad(22.0, 0.0, 0.0, 0.0).gap(2.0).align(Align::Center));
                ui.nm(row).drag = true;
                self.ch.top = top;
                (top, vec![row])
            }
            PillKind::InkBottom => {
                let bottom = panel(ui, Fill::ScrimBottom, 0.0, false, false, Style::stack().h(Size::Px(280.0)).abs(Align::Stretch, Align::End, 0.0, 0.0));
                ui.set_name(bottom, if self.is_av() { fvlang::t("pill.video") } else { fvlang::t("pill.photo") }, "");
                self.layer(ui, bottom, 24.0, true);
                self.ch.file_only.push(bottom);
                self.ch.bottom = bottom;
                // corner counter (a look setting: Big / Small / Hidden): the file number, or a video's time
                if self.s.counter < 2 {
                    let big = self.s.counter == 0;
                    let crow = ui.add(bottom, Kind::Spacer, Style::row().align(Align::End).gap(if big { 10.0 } else { 6.0 }).abs(Align::Start, Align::End, 30.0, if big { 26.0 } else { 36.0 }));
                    self.ch.counter_row = Some(crow);
                    let n = Self::label(ui, crow, "", if big { TextRole::Display } else { TextRole::DisplaySmall });
                    let rest = ui.add(crow, Kind::Label { text: String::new(), role: if big { TextRole::Display2 } else { TextRole::Display2Small }, wrap: false }, Style::leaf().pad(0.0, 0.0, 0.0, if big { 10.0 } else { 4.0 }));
                    ui.set_name(crow, fvlang::t("name.fileNumber"), "");
                    self.ch.counter = Some((n, rest));
                    self.ch.narrow.push((crow, 660.0));
                }
                let br = ui.add(bottom, Kind::Spacer, Style::row().align(Align::Center).gap(14.0).abs(Align::End, Align::End, 28.0, 34.0));
                let disc = if p.sections.first().map(|x| !x.is_empty()).unwrap_or(false) { ui.add(br, Kind::Spacer, Style::row().align(Align::Center).gap(8.0)) } else { br };
                // the capsule only when it has something in it
                let cap = if p.sections.get(1).map(|x| !x.is_empty()).unwrap_or(false) {
                    let cap = ui.add(br, Kind::Panel { fill: Fill::GlassBar(false), radius: 26.0, edge: true, shadow: false }, Style::row().h(Size::Px(52.0)).pad(8.0, 6.0, 8.0, 6.0).gap(2.0).align(Align::Center));
                    ui.set_name(cap, if self.is_av() { fvlang::t("name.videoControls") } else { fvlang::t("name.controls") }, "");
                    cap
                } else {
                    br
                };
                (bottom, vec![disc, cap])
            }
            PillKind::Arrow(next) => {
                let ink = ui.theme.layout == Layout::Ink;
                let h = if next { Align::End } else { Align::Start };
                let holder = if ink {
                    panel(ui, Fill::None, 0.0, false, false, Style::row().abs(h, Align::Center, 8.0, 0.0))
                } else if ui.theme.photo_bar_full {
                    // 1.x's looks: a tall rounded box at the edge, in the look's arrow colour
                    panel(ui, Fill::Arrow, ui.theme.r_small, true, false, Style::row().abs(h, Align::Center, 8.0, 0.0))
                } else {
                    panel(ui, Fill::Arrow, 22.0, true, false, Style::row().abs(h, Align::Center, 16.0, 0.0))
                };
                self.layer(ui, holder, 20.0, true);
                self.ch.file_only.push(holder);
                if next {
                    self.ch.next_arrow = Some(holder);
                } else {
                    self.ch.prev_arrow = Some(holder);
                }
                (holder, vec![holder])
            }
            // Ink has no boxes over the picture (DIRECTION §4): a short top scrim, bare icons on the right
            PillKind::Mini if ui.theme.layout == Layout::Ink => {
                let top = panel(ui, Fill::ScrimTop, 0.0, false, false, Style::col().h(Size::Px(76.0)).abs(Align::Stretch, Align::Start, 0.0, 0.0));
                ui.set_name(top, fvlang::t("action.mini"), "");
                self.layer(ui, top, 0.0, true);
                let row = ui.add(top, Kind::Spacer, Style::row().h(Size::Px(44.0)).w(Size::Fill(1.0)).pad(0.0, 2.0, 6.0, 0.0).gap(0.0).align(Align::Center));
                ui.add(row, Kind::Spacer, Style::leaf().w(Size::Fill(1.0)).h(Size::Fill(1.0)));
                self.ch.top = top;
                self.ch.bottom = top;
                self.ch.info_btn = top;
                self.ch.title = top;
                self.ch.max = top;
                (top, vec![row])
            }
            PillKind::Hold => {
                // 1.32.1's and YouTube's "2x": a small glass pill at the top in the middle, under the top bars; shown
                // only while held (`sync_hold_pill`), never with the fading controls
                let b = panel(ui, Fill::GlassBar(true), 18.0, true, true, Style::row().h(Size::Px(36.0)).pad(4.0, 0.0, 4.0, 0.0).align(Align::Center).abs(Align::Center, Align::Start, 0.0, 72.0));
                ui.set_name(b, fvlang::t("bar.speedHold"), "");
                self.layer(ui, b, 30.0, false);
                self.ch.hold_pill = Some(b);
                let on = self.vid.hold_from.is_some() || self.edit.is_some();
                ui.show(b, on);
                (b, vec![b])
            }
            PillKind::Mini => {
                let tr = panel(ui, Fill::GlassBar(true), 18.0, true, true, Style::row().h(Size::Px(36.0)).pad(2.0, 0.0, 2.0, 0.0).gap(0.0).align(Align::Center).abs(Align::End, Align::Start, 8.0, 8.0));
                ui.set_name(tr, fvlang::t("action.mini"), "");
                self.layer(ui, tr, 24.0, true);
                self.ch.top = tr;
                self.ch.bottom = tr;
                self.ch.info_btn = tr;
                self.ch.title = tr;
                self.ch.max = tr;
                (tr, vec![tr])
            }
        }
    }

    /// One item in a pill, sized and drawn for that pill's look. Returns its node (None: nothing made).
    fn make_item(&mut self, ui: &mut Ui, parent: Id, it: Item, k: PillKind) -> Option<Id> {
        use PillKind as P;
        let ink = matches!(k, P::InkTop | P::InkBottom);
        let halo = matches!(k, P::HaloFile | P::HaloName | P::HaloWindow | P::HaloPhoto | P::HaloVideo);
        // the size of a plain icon button in this pill (None = the button's own size)
        let d: Option<f32> = match k {
            P::InkTop | P::InkBottom | P::NeutralVideo => Some(40.0),
            P::HaloVideo => Some(40.0),
            P::Mini => Some(if ui.theme.layout == Layout::Ink { 38.0 } else { 32.0 }),
            // (GAPS A7, 1.x FitSmallControls: 0.7 as big in a small viewing area)
            P::Arrow(_) => Some((if ui.theme.layout == Layout::Ink { 48.0 } else { 44.0 }) * if self.ch.small { 0.7 } else { 1.0 }),
            P::ClassicBottom => Some(36.0),
            _ => None,
        };
        // 1.x's side arrows are tall boxes (32 x 52)
        let tall = matches!(k, P::Arrow(_)) && ui.theme.photo_bar_full;
        let mut btn = |me: &mut Self, ui: &mut Ui, icon: char, name: &str, tip: &str, a: A| -> Id {
            match d {
                Some(_) if tall => {
                    let b = me.ibtn(ui, parent, icon, name, tip, a);
                    let (tw, th) = if me.ch.small { (24.0, 44.0) } else { (32.0, 52.0) };
                    ui.nm(b).style = Style::leaf().w(Size::Px(tw)).h(Size::Px(th));
                    b
                }
                Some(d) => me.sized(ui, parent, icon, name, tip, a, d),
                None => me.ibtn(ui, parent, icon, name, tip, a),
            }
        };
        let id = match it {
            I::Open if k == P::HaloFile || (k == P::NeutralTop && ui.theme.photo_bar_full) => {
                let b = ui.add(parent, Kind::Button { label: fvlang::t("bar.open").into(), icon: Some(I_OPEN), look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf().h(Size::Px(36.0)));
                let tip = self.tipk(fvlang::t("welcome.openFile"), "open");
                ui.set_name(b, fvlang::t("bar.open"), &tip);
                self.ch.labels.push((b, fvlang::t("bar.open").into(), I_OPEN, I_OPEN, 620.0));
                self.reg(b, A::Open)
            }
            I::Open => {
                let tip = self.tipk(fvlang::t("welcome.openFile"), "open");
                btn(self, ui, I_OPEN, fvlang::t("bar.open"), &tip, A::Open)
            }
            I::Delete => {
                let tip = self.tipk(fvlang::t("btn.delete"), "delete");
                btn(self, ui, I_DELETE, fvlang::t("btn.delete"), &tip, A::Delete)
            }
            I::Copy => {
                let tip = self.tipk(fvlang::t("action.copy"), "copy");
                btn(self, ui, I_COPY, fvlang::t("action.copy"), &tip, A::Copy)
            }
            // (1.x's `rotateLeft=1`: the button turns left, a right-click turns right)
            I::Rotate if self.s.line("rotateLeft") == Some("1") => {
                let tip = self.tipk(fvlang::t("bar.rotateLeftTip"), "rotateLeft");
                btn(self, ui, '\u{F1A0}', fvlang::t("action.rotateLeft"), &tip, A::RotateLeft)
            }
            I::Rotate => {
                let tip = self.tipk(fvlang::t("bar.rotateRightTip"), "rotate");
                btn(self, ui, I_ROTATE, fvlang::t("action.rotate"), &tip, A::Rotate)
            }
            I::More => btn(self, ui, I_MORE, fvlang::t("bar.more"), fvlang::t("bar.moreTip"), A::More),
            I::ShowFolder => btn(self, ui, I_FOLDER, fvlang::t("card.showInFolder"), fvlang::t("card.showInFolder"), A::ShowFolder),
            I::Mini => {
                if k == P::Mini {
                    btn(self, ui, I_MINI, fvlang::t("bar.backToWindow"), fvlang::t("bar.backToWindowTip"), A::Mini)
                } else {
                    {
                    let tip = self.tipk(fvlang::t("action.mini"), "mini");
                    btn(self, ui, I_MINI, fvlang::t("action.mini"), &tip, A::Mini)
                }
                }
            }
            I::OpenWith if k == P::HaloWindow || (k == P::NeutralTop && ui.theme.photo_bar_full) => {
                let b = ui.add(parent, Kind::Button { label: fvlang::t("bar.openWith").into(), icon: Some(I_DOWN), look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf().h(Size::Px(36.0)));
                ui.set_name(b, fvlang::t("bar.openWith"), fvlang::t("fail.openWithOther"));
                self.ch.labels.push((b, fvlang::t("bar.openWith").into(), I_DOWN, I_OPENWITH, 620.0));
                self.reg(b, A::OpenWith)
            }
            I::OpenWith => btn(self, ui, I_OPENWITH, fvlang::t("bar.openWith"), fvlang::t("fail.openWithOther"), A::OpenWith),
            I::Grid => {
                let tip = self.tipk(fvlang::t("bar.gridTip"), "grid");
                btn(self, ui, I_GRID, fvlang::t("menu.allFiles"), &tip, A::Grid)
            }
            I::Slideshow if k == P::HaloPhoto => {
                // Halo's main button on photos
                let b = ui.add(parent, Kind::Button { label: String::new(), icon: Some(I_SLIDESHOW), look: BtnLook::Halo, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Px(56.0)).h(Size::Px(56.0)));
                let tip = self.tipk(fvlang::t("action.slideshow"), "slideshow");
                ui.set_name(b, fvlang::t("action.slideshow"), &tip);
                self.ch.play = Some(b);
                self.reg(b, A::Slideshow)
            }
            I::Slideshow => {
                let tip = self.tipk(fvlang::t("action.slideshow"), "slideshow");
                let b = btn(self, ui, I_SLIDESHOW, fvlang::t("action.slideshow"), &tip, A::Slideshow);
                if self.ch.play.is_none() {
                    self.ch.play = Some(b);
                }
                b
            }
            I::Info => {
                let st = match d {
                    Some(d) => Style::leaf().w(Size::Px(d)).h(Size::Px(d)),
                    None => Style::leaf(),
                };
                let b = ui.add(parent, Kind::Button { label: String::new(), icon: Some(I_INFO), look: BtnLook::Subtle, toggle: Some(self.info_open), on: Anim::new(if self.info_open { 1.0 } else { 0.0 }) }, st);
                let tip = self.tipk(fvlang::t("action.info"), "info");
                ui.set_name(b, fvlang::t("info.title"), &tip);
                self.ch.info_btn = b;
                self.reg(b, A::Info)
            }
            I::ZoomOut => {
                let tip = self.tipk(fvlang::t("action.zoomOut"), "zoomOut");
                btn(self, ui, I_ZOUT, fvlang::t("action.zoomOut"), &tip, A::ZoomOut)
            }
            I::ZoomIn => {
                let tip = self.tipk(fvlang::t("action.zoomIn"), "zoomIn");
                btn(self, ui, I_ZIN, fvlang::t("action.zoomIn"), &tip, A::ZoomIn)
            }
            I::Fit => {
                let tip = self.tipk(fvlang::t("action.fit"), "fit");
                btn(self, ui, I_FIT, fvlang::t("menu.fit"), &tip, A::Fit)
            }
            I::Full => {
                // (every way in and out makes the bars again, so the button always says what it does)
                let (icon, name) = (self.full_icon(), self.full_name());
                let tip = self.tipk(name, "fullscreen");
                btn(self, ui, icon, name, &tip, A::Full)
            }
            I::ZoomSlider => {
                let w = if halo { 84.0 } else { 110.0 };
                let sl = ui.add(parent, Kind::Slider { value: 0.0, min: 0.0, max: 100.0, step: 0.0, shown: Anim::new(0.0), drag: false, thumb: Anim::new(0.0) }, Style::leaf().w(Size::Px(w)));
                ui.set_name(sl, fvlang::t("bar.zoom"), "");
                self.ch.zoom_slider = Some(sl);
                sl
            }
            I::ZoomPct => {
                let b = self.pct_button(ui, parent);
                self.ch.zoom_pct = Some(b);
                b
            }
            I::Minimize | I::Maximize if self.fullscreen => return None,
            I::Minimize | I::Maximize | I::Close => {
                let (icon, name, a) = match it {
                    I::Minimize => (I_MIN, fvlang::t("bar.minimize"), A::Min),
                    I::Maximize => (I_MAX, fvlang::t("bar.maximize"), A::Max),
                    _ => (I_CLOSE, fvlang::t("bar.close"), A::Close),
                };
                let b = match k {
                    P::NeutralTop => self.caption(ui, parent, icon, name, it == I::Close, a, 46.0),
                    P::InkTop => self.caption(ui, parent, icon, name, it == I::Close, a, if it == I::Close { 44.0 } else { 40.0 }),
                    _ => btn(self, ui, icon, name, name, a),
                };
                if it == I::Maximize {
                    ui.nm(b).maxbtn = true;
                    self.ch.max = b;
                }
                b
            }
            I::Prev => {
                let tip = self.tipk(fvlang::t("bar.previous"), "previous");
                btn(self, ui, I_PREV, fvlang::t("bar.previous"), &tip, A::Prev)
            }
            I::Next => {
                let tip = self.tipk(fvlang::t("bar.next"), "next");
                btn(self, ui, I_NEXT, fvlang::t("bar.next"), &tip, A::Next)
            }
            I::Play => {
                if !self.is_av() {
                    return None;
                }
                match k {
                    P::HaloVideo => self.main_play(ui, parent, if ui.theme.main_btn == MainBtn::Glass { BtnLook::Orb } else { BtnLook::Halo }, 48.0),
                    P::InkBottom => self.main_play(ui, parent, BtnLook::Disc, 64.0),
                    P::Mini => self.main_play(ui, parent, BtnLook::Subtle, 32.0),
                    _ => self.main_play(ui, parent, BtnLook::Subtle, 40.0),
                }
            }
            I::SkipBack | I::SkipFwd => {
                if !self.is_av() {
                    return None;
                }
                self.skip_btn(ui, parent, it == I::SkipBack, if k == P::HaloVideo { 42.0 } else { 40.0 })
            }
            I::Mute => {
                if !self.is_av() {
                    return None;
                }
                let b = self.vbtn(ui, parent, if self.s.muted { I_MUTE } else { I_VOLUME }, fvlang::t("menu.mute"), &self.tipk(fvlang::t("bar.muteTip"), "mute"), A::Mute, d.unwrap_or(40.0));
                self.ch.vvol = Some(b);
                // the track button right beside it (1.x): only a video with 2+ sources shows it (sync_video_ui)
                if self.cur.as_ref().and_then(|p| files::media_of(p)) == Some(Media::Video) && k != P::Mini {
                    let t = self.vbtn(ui, parent, '\u{F1DB}', fvlang::t("bar.tracks"), fvlang::t("bar.tracksTip"), A::Tracks, d.unwrap_or(40.0));
                    if let Kind::Button { toggle, .. } = &mut ui.nm(t).kind {
                        *toggle = Some(false);
                    }
                    let n = self.vid.sources.lock().unwrap().len();
                    ui.show(t, n >= 2);
                    self.ch.vtracks = Some(t);
                }
                b
            }
            I::Volume => {
                if !self.is_av() {
                    return None;
                }
                let w = if halo { 64.0 } else { 80.0 };
                let sl = ui.add(parent, Kind::Slider { value: self.s.volume * 100.0, min: 0.0, max: 200.0, step: 0.0, shown: Anim::new(self.s.volume * 100.0), drag: false, thumb: Anim::new(0.0) }, Style::leaf().w(Size::Px(w)));
                ui.set_name(sl, fvlang::t("name.volume"), "");
                self.ch.vvol_slider = Some(sl);
                // 2.0.0 (final check): the arrow keys on the focused slider step 5%, like the volume keys (they stepped
                // 2%, a fourth step size. `--vol-keystep-old` = before)
                let mut ks = std::mem::take(&mut ui.key_steps);
                ks.retain(|k| ui.alive(k.0) && k.0 != sl);
                ui.key_steps = ks;
                if !util::flag("--vol-keystep-old") {
                    ui.key_steps.push((sl, 5.0));
                }
                let keep: Vec<(Id, f32)> = ui.wheel_steps.iter().copied().filter(|w| w.0 != sl && ui.alive(w.0)).collect();
                ui.wheel_steps = keep;
                // the slider's wheel: 10 a notch; the speaker's: 5 (the user's choice, 1 Dec: keep both sizes)
                ui.wheel_steps.push((sl, 10.0));
                sl
            }
            I::Repeat => {
                if !self.is_av() {
                    return None;
                }
                let b = self.repeat_btn(ui, parent, d.unwrap_or(40.0));
                // the subtitles button right after it (1.x): only while the file has subtitles (sync_video_ui),
                // in the accent colour while they show
                if k != P::Mini {
                    let s = self.vbtn(ui, parent, '\u{E7F0}', fvlang::t("cap.subtitles"), fvlang::t("cap.subtitlesTip"), A::Subs, d.unwrap_or(40.0));
                    let on = self.subs_on();
                    if let Kind::Button { toggle, on: a, .. } = &mut ui.nm(s).kind {
                        *toggle = Some(on);
                        a.set(if on { 1.0 } else { 0.0 });
                    }
                    ui.show(s, self.has_subs());
                    self.ch.vsubs = Some(s);
                }
                b
            }
            I::Speed => {
                if !self.is_av() {
                    return None;
                }
                self.speed_chip(ui, parent, if halo { 28.0 } else { 32.0 })
            }
            I::VideoMore => {
                if !self.is_av() {
                    return None;
                }
                btn(self, ui, I_MORE, fvlang::t("bar.more"), fvlang::t("bar.videoMoreTip"), A::VideoMore)
            }
            I::Time | I::Duration => {
                if !self.is_av() {
                    return None;
                }
                let l = ui.add(parent, Kind::Label { text: "0:00".into(), role: if it == I::Time { TextRole::Caption } else { TextRole::Caption2 }, wrap: false }, Style::leaf());
                if it == I::Time {
                    self.ch.vtime = Some(l);
                } else {
                    self.ch.vdur = Some(l);
                }
                l
            }
            I::Seek => {
                if !self.is_av() {
                    return None;
                }
                self.seek_slider(ui, parent)
            }
            I::HoldSpeed => {
                let b = ui.add(parent, Kind::Button { label: "2x".into(), icon: Some('\u{F1A4}'), look: BtnLook::Subtle, toggle: None, on: Anim::new(0.0) }, Style::leaf().h(Size::Px(32.0)));
                ui.set_name(b, fvlang::t("bar.speedHold"), "");
                b
            }
            I::Title => {
                let role = if ink { TextRole::OnPicture } else if halo { TextRole::Strong } else { TextRole::Body };
                let t = Self::label(ui, parent, "", role);
                ui.nm(t).drag = true;
                self.ch.title = t;
                t
            }
            I::Facts => {
                let f = if ink {
                    let f = Self::label(ui, parent, "", TextRole::OnPicture2);
                    ui.nm(f).drag = true;
                    f
                } else {
                    ui.add(parent, Kind::Label { text: String::new(), role: TextRole::Secondary, wrap: false }, Style::leaf().pad(6.0, 0.0, 10.0, 0.0))
                };
                self.ch.facts = Some(f);
                f
            }
            I::Divider => {
                // Ink: a little air on both sides
                let air = match k {
                    P::InkTop => 6.0,
                    P::InkBottom => 4.0,
                    _ => 0.0,
                };
                if air > 0.0 {
                    ui.add(parent, Kind::Spacer, Style::leaf().w(Size::Px(air)));
                }
                let dv = Self::divider(ui, parent, if k == P::NeutralPhoto { 24.0 } else { 20.0 });
                if air > 0.0 {
                    ui.add(parent, Kind::Spacer, Style::leaf().w(Size::Px(air)));
                }
                dv
            }
            I::Gap => {
                let w = match k {
                    P::NeutralTop => 8.0,
                    P::InkTop => 10.0,
                    _ => 6.0,
                };
                ui.add(parent, Kind::Spacer, Style::leaf().w(Size::Px(w)))
            }
            I::Flex => Self::spacer(ui, parent),
        };
        Some(id)
    }
}
