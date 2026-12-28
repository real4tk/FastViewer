// Drawing each kind of node into display-list commands. Colours, corners and sizes come from the theme only.
use crate::gfx::Cmd;
use crate::util::ClampOk;
use crate::text::Laid;
use crate::ui::*;
use crate::theme::{Glass, MainBtn, SliderStyle};
use crate::util::{Color, Rect};

thread_local! {
    /// The look draws line icons (set at the start of every paint).
    static LINES: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Clear glass (Halo): light text and icons get a soft shadow so they stay readable over a bright picture.
    static CLEAR: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Ink without its dark shade: that shadow all round and stronger, or white text is lost on a white picture.
    static BARE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Tests (`Ui::lint`): every text drawn while a lint pass records: (node, x, y, w, h, cut with "...", layout key).
    pub(crate) static LINT_REC: std::cell::RefCell<Option<Vec<(Id, f32, f32, f32, f32, bool, usize)>>> = const { std::cell::RefCell::new(None) };
    static LINT_NODE: std::cell::Cell<Id> = const { std::cell::Cell::new(0) };
}

/// Icons Segoe has no glyph for: drawn as lines in every look (Neutral too).
/// Icons that only exist as line icons (no Segoe glyph): drawn as lines in every look.
/// The play and pause signs too (30 Nov 2026): drawn out of whole pixels in every look (gfx.rs `Cmd::Icon`), so the
/// pause sign's bars are the same width and sharp, also while its button is pressed (Segoe's glyph blurred then).
fn always_lines(g: char) -> bool {
    ('\u{F1A0}'..='\u{F1FF}').contains(&g) || g == '\u{E768}' || g == '\u{E769}'
}

/// The trim handles' colour and their grip's: the accent when it stands out on the dark filmstrip (3:1), else white.
pub(crate) fn trim_handle_colours(t: &crate::theme::Theme) -> (Color, Color) {
    let strip = Color::grey(0.08, 1.0);
    if crate::theme::contrast(t.accent.alpha(1.0), strip) >= 3.0 {
        (t.accent.alpha(1.0), t.accent_fg.alpha(0.9))
    } else {
        (Color::grey(1.0, 1.0), Color::grey(0.08, 0.85))
    }
}

pub(crate) fn text(out: &mut Vec<Cmd>, l: &Laid, x: f32, y: f32, color: Color) {
    LINT_REC.with(|r| {
        if let Some(v) = r.borrow_mut().as_mut() {
            if color.a > 0.08 {
                v.push((LINT_NODE.with(|n| n.get()), x, y, l.w, l.h, l.trimmed, crate::text::lint_key(l)));
            }
        }
    });
    if CLEAR.with(|c| c.get()) && color.a > 0.5 && color.luminance() > 0.5 {
        let sh = |out: &mut Vec<Cmd>, dx: f32, dy: f32, a: f32| match l.glyph.filter(|g| LINES.with(|c| c.get()) || always_lines(*g)).and_then(crate::icons::index) {
            Some(idx) => out.push(Cmd::Icon { idx, cx: x + l.w / 2.0 + dx, cy: y + l.h / 2.0 + dy, size: l.size + 2.0, color: Color::grey(0.0, a) }),
            None => out.push(Cmd::Text { layout: l.layout.clone(), x: x + dx, y: y + dy, color: Color::grey(0.0, a) }),
        };
        let bare = BARE.with(|c| c.get());
        // a bare icon (Ink's arrows and top row, the clear bars) also gets a soft dark halo: over snow or a white
        // wall the offset shadow alone left a white icon unreadable
        if l.glyph.is_some() {
            let s = l.size + 2.0;
            let r = Rect::new(x + l.w / 2.0 - s / 2.0, y + l.h / 2.0 - s / 2.0, s, s);
            out.push(Cmd::Glow { r, radius: s / 2.0, size: 12.0, color: Color::grey(0.0, if bare { 0.7 } else { 0.32 }) });
        }
        if bare && l.glyph.is_none() {
            for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
                sh(out, dx, dy, 0.4);
            }
            for (dx, dy) in [(-1.6, -1.6), (1.6, -1.6), (-1.6, 1.6), (1.6, 1.6), (0.0, 2.4)] {
                sh(out, dx, dy, 0.12);
            }
        }
        sh(out, 0.0, 1.0, 0.45);
        sh(out, 0.5, 1.5, 0.25);
    }
    if let Some(idx) = l.glyph.filter(|g| LINES.with(|c| c.get()) || always_lines(*g)).and_then(crate::icons::index) {
        // the line icon in the middle of the box the glyph would take, a little bigger (16 -> 18 px)
        out.push(Cmd::Icon { idx, cx: x + l.w / 2.0, cy: y + l.h / 2.0, size: l.size + 2.0, color });
        return;
    }
    out.push(Cmd::Text { layout: l.layout.clone(), x, y, color });
}

/// A text of several runs: the marked ones in the second colour.
fn rich_text(out: &mut Vec<Cmd>, l: &Laid, x: f32, y: f32, color: Color, second: Color, size: f32, runs: &[crate::text::Run]) {
    // (where a piece begins, its length, in the second colour?)
    let mut parts: Vec<(u32, u32, bool)> = Vec::new();
    let mut stress = Vec::new();
    let mut at = 0u32;
    for r in runs {
        let n = r.drawn().encode_utf16().count() as u32;
        if r.text.contains('\u{301}') {
            let (mut i, mut big) = (at, false);
            for ch in r.text.chars() {
                if ch == '\u{301}' {
                    stress.push((i.saturating_sub(1), big, r));
                } else {
                    i += ch.len_utf16() as u32;
                    big = ch.is_uppercase();
                }
            }
        }
        match parts.last_mut() {
            Some(p) if p.2 == r.second => p.1 += n,
            _ => parts.push((at, n, r.second)),
        }
        at += n;
    }
    // stress marks: a short stroke over the middle of the letter, leaning right, in the letter's own colour
    for (i, big, r) in stress {
        let em = if r.size > 0.0 { r.size } else { size };
        if let Some(q) = crate::text::TextSys::range_rects(&l.layout.0, i, 1).first().filter(|q| q.2 > 0.0) {
            let (mid, base) = (x + q.0 + q.2 / 2.0, y + q.1 + l.baseline);
            let low = base - em * if big { 0.79 } else { 0.61 };
            out.push(Cmd::Line { x0: mid - em * 0.035, y0: low, x1: mid + em * 0.085, y1: low - em * 0.15, color: if r.second { second } else { color }, width: (em * if r.bold || em > 20.0 { 0.095 } else { 0.08 }).max(1.0) });
        }
    }
    if parts.len() < 2 {
        return text(out, l, x, y, if parts.first().is_some_and(|p| p.2) { second } else { color });
    }
    text(out, l, x, y, color);
    // (the shadow copies on clear glass stay as they are: only the text itself, drawn last, has two colours)
    out.pop();
    // Each piece is the same layout drawn inside its own boxes. (Never by marking the layout itself: the graphics thread
    // draws it while this thread may be measuring the same one, and Windows' text code crashed on that.)
    let pieces = parts.into_iter().flat_map(|(at, n, two)| crate::text::TextSys::range_rects(&l.layout.0, at, n).into_iter().map(move |q| (q, two)));
    for (q, two) in pieces {
        // (a letter may stick out a little where the line begins)
        let lead = if q.0 < 0.5 { 3.0 } else { 0.0 };
        out.push(Cmd::Clip(Rect::new(x + q.0 - lead, y + q.1, q.2 + lead, q.3)));
        out.push(Cmd::Text { layout: l.layout.clone(), x, y, color: if two { second } else { color } });
        out.push(Cmd::Unclip);
    }
}

/// Settings search: a soft box behind each matched word (the look's text colour at low strength, or its accent where
/// the accent is a real colour that shows on the page; Ink: the text colour, stronger). Drawn under the text.
fn marks(ui: &Ui, id: Id, t: &crate::theme::Theme, l: &Laid, x: f32, y: f32, out: &mut Vec<Cmd>) {
    let Some(rs) = ui.marks.get(&id) else { return };
    let page = crate::theme::over(t.card, t.window.alpha(1.0));
    let acc = crate::theme::over(t.accent, page);
    let (hs, sat) = { let (_, s, v) = to_hsv(t.accent); (v, s) };
    let fill = if t.select_inverse {
        t.text.alpha(0.24)
    } else if sat > 0.3 && hs > 0.35 && crate::theme::contrast(acc, page) > 1.5 {
        t.accent.alpha(0.34)
    } else {
        t.text.alpha(0.17)
    };
    for &(s, n) in rs {
        for (rx, ry, rw, rh) in crate::text::TextSys::range_rects(&l.layout.0, s, n) {
            out.push(Cmd::Rect { r: Rect::new(x + rx - 2.0, y + ry + 1.0, rw + 4.0, rh - 1.0), radius: 4.0, fill });
        }
    }
}

/// An icon (glyph layout) centred on a point: the look's line icon where it has one.
pub fn icon_at(out: &mut Vec<Cmd>, l: &Laid, cx: f32, cy: f32, color: Color) {
    text(out, l, (cx - l.w / 2.0).round(), (cy - l.h / 2.0).round(), color);
}

fn centered(out: &mut Vec<Cmd>, l: &Laid, r: Rect, color: Color) {
    text(out, l, (r.x + (r.w - l.w) / 2.0).round(), (r.y + (r.h - l.h) / 2.0).round(), color);
}

/// A scroll area's clip: rows fade out softly at its top once scrolled (under a header, Settings) and at its bottom
/// while more follows, instead of a hard cut. The fade grows with the scroll (no fade at the very top).
fn scroll_clip(ui: &Ui, id: Id) -> Cmd {
    let r = ui.nodes[id].rect;
    let (top, bottom) = match &ui.nodes[id].kind {
        Kind::Scroll(s) => {
            let o = s.offset.get();
            (o.clamp(0.0, SCROLL_FADE), (s.max - o).clamp(0.0, SCROLL_FADE))
        }
        _ => (0.0, 0.0),
    };
    Cmd::FadeClip { r, top, bottom }
}

/// How far (DIPs) rows fade out at a scroll area's edges.
pub const SCROLL_FADE: f32 = 28.0;

fn scale_about(s: f32, cx: f32, cy: f32) -> [f32; 6] {
    [s, 0.0, 0.0, s, cx * (1.0 - s), cy * (1.0 - s)]
}

pub fn paint_tree(ui: &mut Ui, id: Id, out: &mut Vec<Cmd>, layer_root: Option<Id>) {
    LINES.with(|c| c.set(ui.theme.lines));
    // Halo's clear glass, and Ink (no boxes over the picture: its text and icons always carry a soft shadow, §4)
    CLEAR.with(|c| c.set(ui.theme.text_shadow || ui.theme.glass == Glass::Clear));
    BARE.with(|c| c.set(ui.theme.no_shade));
    {
        let n = &ui.nodes[id];
        if !n.shown {
            return;
        }
        if n.layer.is_some() && Some(id) != layer_root {
            return; // drawn on its own surface
        }
    }
    let r = ui.nodes[id].rect;
    // partial redraw: a node outside the area is skipped (its children may still reach into it)
    let skip = match ui.paint_clip {
        Some(c) => {
            let b = ui.paint_bounds(id);
            b.intersect(&c).w <= 0.0 || b.intersect(&c).h <= 0.0
        }
        None => false,
    };
    if skip {
        let is_scroll = matches!(ui.nodes[id].kind, Kind::Scroll(_));
        if is_scroll {
            out.push(scroll_clip(ui, id));
        }
        for c in ui.nodes[id].children.clone() {
            paint_tree(ui, c, out, layer_root);
        }
        if is_scroll {
            out.push(Cmd::Unopacity);
        }
        return;
    }
    crate::anim::take_active();
    // buttons squish as a whole; a switch squishes only its track and knob (paint.rs Switch), never its label
    let squishy = matches!(ui.nodes[id].kind, Kind::Button { .. }) || (OLD_SQUISH.with(|o| *o) && matches!(ui.nodes[id].kind, Kind::Switch { .. }));
    let s = if squishy && ui.theme.motion.moves() {
        let p = ui.nodes[id].press.get();
        1.0 - (1.0 - ui.theme.motion.squish) * p
    } else {
        1.0
    };
    if s != 1.0 {
        out.push(Cmd::Transform(scale_about(s, r.cx(), r.cy())));
    }
    let fade = ui.nodes[id].fade.get();
    if fade < 0.999 {
        out.push(Cmd::Opacity(fade.max(0.0)));
    }
    LINT_NODE.with(|n| n.set(id));
    paint_node(ui, id, out);
    note_active(ui, id);
    let kids = ui.nodes[id].children.clone();
    let is_scroll = matches!(ui.nodes[id].kind, Kind::Scroll(_));
    if is_scroll {
        out.push(scroll_clip(ui, id));
    }
    for c in kids {
        paint_tree(ui, c, out, layer_root);
    }
    if is_scroll {
        out.push(Cmd::Unopacity);
        crate::anim::take_active();
        scroll_bar(ui, id, out);
        note_active(ui, id);
    }
    if ui.focus == Some(id) && ui.focus_visible {
        let t = &ui.theme;
        let pill = t.pills && matches!(ui.nodes[id].kind, Kind::Button { .. } | Kind::Dropdown { .. } | Kind::Segmented { .. } | Kind::KeyBox { .. });
        let (sw, sh) = (t.switch_w, t.switch_h);
        let rad = match &ui.nodes[id].kind {
            Kind::Switch { .. } => sh / 2.0 + 3.0,
            Kind::Button { look: BtnLook::Caption | BtnLook::CaptionClose, .. } => 3.0,
            _ if pill => r.h / 2.0 + 3.0,
            _ => t.r_small + 3.0,
        };
        let fr = match &ui.nodes[id].kind {
            Kind::Switch { .. } => Rect::new(r.x - 3.0, r.cy() - sh / 2.0 - 3.0, sw + 6.0, sh + 6.0),
            _ => r.inset(-3.0),
        };
        out.push(Cmd::Stroke { r: fr, radius: rad, color: ui.theme.focus, width: 2.0 });
    }
    if fade < 0.999 {
        out.push(Cmd::Unopacity);
    }
    if s != 1.0 {
        out.push(Cmd::Untransform);
    }
}

/// A node that read a running animation while painting gets its part redrawn next frame.
fn note_active(ui: &mut Ui, id: Id) {
    if crate::anim::take_active() {
        let b = ui.paint_bounds(id);
        ui.paint_active = Some(ui.paint_active.map(|a| a.union(&b)).unwrap_or(b));
    }
}

fn scroll_bar(ui: &mut Ui, id: Id, out: &mut Vec<Cmd>) {
    // a scroll view gliding after the wheel: lay its content out again next frame
    let glide = match &mut ui.nodes[id].kind {
        Kind::Scroll(s) if !s.offset.done() => {
            let _ = s.offset.get();
            true
        }
        _ => false,
    };
    if glide {
        ui.layout_dirty = true;
    }
    let r = ui.nodes[id].rect;
    let (mx, my) = ui.mouse;
    let inside = ui.mouse_in && r.contains(mx, my);
    let fast = ui.theme.motion.ms(ui.theme.motion.fast);
    let c = ui.theme.scroll_thumb;
    let s = match &mut ui.nodes[id].kind {
        Kind::Scroll(s) | Kind::List { scroll: s, .. } => s,
        Kind::Grid(g) if !g.strip => &mut g.scroll,
        _ => return,
    };
    let want = if inside || !s.offset.done() || s.thumb_drag.is_some() { 1.0 } else { 0.0 };
    s.bar.to(want, fast, crate::anim::Curve::Out3);
    let a = s.bar.get();
    if let Some(t) = scroll_thumb(r, s) {
        if a > 0.01 {
            let wide = if inside && mx > r.r() - 14.0 || s.thumb_drag.is_some() { 6.0 } else { 3.0 };
            let tr = Rect::new(r.r() - 3.0 - wide, t.y + 2.0, wide, t.h - 4.0);
            out.push(Cmd::Rect { r: tr, radius: wide / 2.0, fill: c.alpha(a) });
        }
    }
}

fn paint_node(ui: &mut Ui, id: Id, out: &mut Vec<Cmd>) {
    let t = &ui.theme;
    let n = &ui.nodes[id];
    let r = n.rect;
    let enabled = n.enabled;
    let fg = if enabled { t.text } else { t.text_off };
    match &n.kind {
        Kind::Panel { fill, radius, edge, shadow } => {
            // clear glass: every menu-like card (panes, dialogs, the volume / speed popups) is one shaded clear card
            if clear_on(t) && matches!(fill, Fill::Flyout | Fill::Pop | Fill::Pane | Fill::Dialog) {
                use crate::looks::own;
                let (c, e) = match fill {
                    Fill::Flyout => ((own::MENU, t.flyout), (own::MENU_EDGE, t.flyout_edge)),
                    Fill::Pop => ((own::FLOAT, t.surface), (own::FLOAT_EDGE, t.surface_edge)),
                    Fill::Pane => ((own::PANEL, t.panel), (own::PANEL_EDGE, t.panel_edge)),
                    _ => ((own::DIALOG, t.dialog), (own::DIALOG_EDGE, t.dialog_edge)),
                };
                clear_card(out, t, r, *radius, ui.glass, c, e);
                return;
            }
            if *shadow {
                out.push(Cmd::Shadow { r, radius: *radius, size: 18.0, color: t.shadow });
            }
            match fill {
                Fill::None => {}
                Fill::Reading => {
                    let mut solid = crate::theme::over(t.panel, Color { a: 1.0, ..t.window });
                    // (a Custom look whose text and pane colours are close: a plain dark or light card instead)
                    if crate::theme::contrast(t.text.alpha(1.0), solid) < 4.5 {
                        solid = if crate::theme::contrast(t.text.alpha(1.0), Color::grey(0.125, 1.0)) >= 4.5 { Color::grey(0.125, 1.0) } else { Color::grey(0.953, 1.0) };
                    }
                    out.push(Cmd::Rect { r, radius: *radius, fill: solid.alpha(0.96) });
                }
                Fill::Placeholder => {
                    let base = Color { a: 1.0, ..t.window };
                    out.push(Cmd::Rect { r, radius: *radius, fill: crate::theme::over(t.text.alpha(0.07), base) });
                    out.push(Cmd::Stroke { r, radius: *radius, color: t.text.alpha(0.12), width: 1.0 });
                }
                // (a see-through look in full screen: the look's own full screen colour, never see-through, like 1.x. The
                // blurred windows behind stood beside a tall video)
                Fill::Window if ui.full && t.window.a < 0.999 && !crate::util::flag("--full-see-old") => out.push(Cmd::Rect { r, radius: *radius, fill: Color { a: 1.0, ..t.full } }),
                Fill::Window => out.push(Cmd::Rect { r, radius: *radius, fill: t.window }),
                Fill::Surface => out.push(Cmd::Rect { r, radius: *radius, fill: t.surface }),
                // a pane holds text over the picture: at least 88% of the look's own pane colour (on its window colour),
                // so a see-through pane (Liquid Glass, a see-through Custom look) stays readable over a bright photo
                Fill::Pane if t.panel.a < 0.88 => {
                    let solid = crate::theme::over(t.panel, Color { a: 1.0, ..t.window });
                    out.push(Cmd::Rect { r, radius: *radius, fill: solid.alpha(0.88) });
                }
                Fill::Pane => out.push(Cmd::Rect { r, radius: *radius, fill: t.panel }),
                Fill::Dialog => out.push(Cmd::Rect { r, radius: *radius, fill: t.dialog }),
                Fill::FlyoutSolid => out.push(Cmd::Rect { r, radius: *radius, fill: crate::theme::over(t.flyout, Color { a: 1.0, ..t.window }) }),
                Fill::Flyout => match ui.glass.filter(|_| t.menu_glass && t.glass == Glass::Frosted) {
                    Some((img, dst)) => out.push(Cmd::Glass { r, radius: *radius, image: img, image_dst: dst, tint: t.flyout, frost: t.frost }),
                    None => out.push(Cmd::Rect { r, radius: *radius, fill: t.flyout }),
                },
                Fill::Control => out.push(Cmd::Rect { r, radius: *radius, fill: t.control }),
                Fill::Dim => out.push(Cmd::Rect { r, radius: 0.0, fill: t.dim }),
                Fill::Scrim | Fill::ScrimTop | Fill::ScrimBottom if t.no_shade => {}
                Fill::Scrim => {
                    // over the picture's own box (not the empty space around it), like 1.x
                    let p = ui.image_place.filter(|(_, ang, ..)| ang.abs() < 0.01).map(|(d, ..)| d).unwrap_or(r);
                    let (x0, y0, x1, y1) = (p.x.max(r.x), p.y.max(r.y), p.r().min(r.r()), p.b().min(r.b()));
                    if x1 > x0 && y1 > y0 {
                        out.push(Cmd::Rect { r: Rect::new(x0, y0, x1 - x0, y1 - y0), radius: 0.0, fill: Color::grey(0.0, if t.dark { 0.2 } else { 0.15 }) });
                    }
                }
                Fill::Shade(top) => {
                    // eased: most of it near the edge, a long soft tail (no visible band)
                    let c = if t.dark { Color::grey(0.0, 0.46) } else { Color::grey(1.0, 0.58) };
                    let mid = c.alpha(c.a * 0.30);
                    let stops = if *top { [(0.0, c), (0.38, mid), (1.0, c.alpha(0.0))] } else { [(0.0, c.alpha(0.0)), (0.62, mid), (1.0, c)] };
                    out.push(Cmd::VGradient { r, stops });
                }
                Fill::ScrimTop => {
                    let c = t.bar_own(true).unwrap_or(Color::grey(0.0, 1.0));
                    let b = |a: f32| c.alpha(c.a * a);
                    out.push(Cmd::VGradient { r, stops: [(0.0, b(0.74)), (0.55, b(0.35)), (1.0, b(0.0))] });
                }
                Fill::ScrimBottom => {
                    let c = t.bar_own(false).unwrap_or(Color::grey(0.0, 1.0));
                    let b = |a: f32| c.alpha(c.a * a);
                    out.push(Cmd::VGradient { r, stops: [(0.0, b(0.0)), (0.5, b(0.32)), (1.0, b(0.78))] });
                }
                Fill::Divider => out.push(Cmd::Rect { r, radius: 0.0, fill: t.divider }),
                Fill::Trim(k) => {
                    let white = Color::grey(1.0, 1.0);
                    // the handles and the part's frame: 1.32.1's (14 DIPs wide, the outer corners round, a grip that
                    // is longer on the handle the arrow keys move, a 3 DIP band along the top and bottom of the part)
                    // in the accent, or white when the accent doesn't stand out on the dark strip (round 3, 6 Dec
                    // 2026: with a black accent only the grip showed, as thin white lines that were hard to
                    // see and grab); a dark hairline round them reads on any picture
                    let (hc, grip) = trim_handle_colours(t);
                    let hair = Color::grey(0.0, 0.45);
                    match k {
                        0 => out.push(Cmd::Rect { r, radius: 0.0, fill: Color::grey(0.0, 0.58) }),
                        1 => {
                            for y in [r.y, r.b() - 3.0] {
                                let band = Rect::new(r.x, y, r.w, 3.0);
                                out.push(Cmd::Rect { r: band.inset(-1.0), radius: 0.0, fill: hair });
                                out.push(Cmd::Rect { r: band, radius: 0.0, fill: hc });
                            }
                        }
                        2 | 6 | 7 | 8 => {
                            // 2 / 7: the start (round on the left), 6 / 8: the end; 7 / 8: the one the keys move
                            let start = *k == 2 || *k == 7;
                            out.push(Cmd::Rect { r: r.inset(-1.0), radius: 7.0, fill: hair });
                            out.push(Cmd::Rect { r, radius: 6.0, fill: hc });
                            // (square on the inside, where the band joins)
                            let inner = if start { Rect::new(r.cx(), r.y, r.w / 2.0, r.h) } else { Rect::new(r.x, r.y, r.w / 2.0, r.h) };
                            out.push(Cmd::Rect { r: inner, radius: 0.0, fill: hc });
                            let gh = if *k >= 7 { 26.0 } else { 16.0 };
                            let g = Rect::new((r.cx() - 1.0).round(), r.cy() - gh / 2.0, 2.0, gh);
                            out.push(Cmd::Rect { r: g, radius: 1.0, fill: grip });
                        }
                        3 => {
                            out.push(Cmd::Rect { r: r.inset(-1.0), radius: 2.0, fill: Color::grey(0.0, 0.45) });
                            out.push(Cmd::Rect { r, radius: 1.0, fill: white });
                        }
                        4 => out.push(Cmd::Rect { r, radius: r.h / 2.0, fill: t.text.alpha(0.22) }),
                        _ => out.push(Cmd::Rect { r, radius: r.h / 2.0, fill: t.text.alpha(0.75) }),
                    }
                }
                Fill::Crop(k) => {
                    match k {
                        0 => out.push(Cmd::Rect { r, radius: 0.0, fill: Color::grey(0.0, 0.55) }),
                        1 => {
                            out.push(Cmd::Stroke { r: r.inset(-1.0), radius: 0.0, color: Color::grey(0.0, 0.40), width: 1.0 });
                            out.push(Cmd::Stroke { r, radius: 0.0, color: Color::grey(1.0, 0.95), width: 1.5 });
                            let line = Color::grey(1.0, 0.38);
                            for i in 1..3 {
                                let x = r.x + r.w * i as f32 / 3.0;
                                let y = r.y + r.h * i as f32 / 3.0;
                                out.push(Cmd::Rect { r: Rect::new(x - 0.5, r.y, 1.0, r.h), radius: 0.0, fill: line });
                                out.push(Cmd::Rect { r: Rect::new(r.x, y - 0.5, r.w, 1.0), radius: 0.0, fill: line });
                            }
                        }
                        3..=6 => {
                            // (round 7: a corner's bracket, an L of two white arms 4 DIPs thick along the frame's
                            // lines, inside the frame, with a dark edge so it shows on a bright picture too)
                            if r.w >= 1.0 && r.h >= 1.0 {
                                let th = 4.0f32.min(r.w).min(r.h);
                                let (left, top) = (*k == 3 || *k == 6, *k == 3 || *k == 4);
                                let hx = Rect::new(r.x, if top { r.y } else { r.b() - th }, r.w, th);
                                let vy = Rect::new(if left { r.x } else { r.r() - th }, r.y, th, r.h);
                                for a in [hx, vy] {
                                    out.push(Cmd::Rect { r: a.inset(-1.0), radius: 2.5, fill: Color::grey(0.0, 0.6) });
                                }
                                for a in [hx, vy] {
                                    out.push(Cmd::Rect { r: a, radius: 1.5, fill: Color::grey(1.0, 1.0) });
                                }
                            }
                        }
                        _ => {
                            // (round 6: 1.32.1's handles, 12 white squares with a dark edge; round 7: the bars on the
                            // sides' middles; a hidden side handle has no size)
                            if r.w >= 1.0 && r.h >= 1.0 {
                                out.push(Cmd::Rect { r: r.inset(-1.0), radius: 3.0, fill: Color::grey(0.0, 0.6) });
                                out.push(Cmd::Rect { r, radius: 2.0, fill: Color::grey(1.0, 1.0) });
                            }
                        }
                    }
                }
                Fill::VeilAll => tinted(out, r, *radius, VEIL_COLUMN, page_own(t)),
                Fill::EditVeil => out.push(Cmd::Rect { r, radius: 0.0, fill: Color::grey(0.0, 0.26) }),
                Fill::DropRing => {
                    // the look cards' ring colour, 2 DIPs, a faint veil inside; a dark hairline outside keeps it seen
                    // on a bright picture
                    let ring = if t.glows || t.select_inverse { t.text } else { t.accent_fg };
                    out.push(Cmd::Rect { r, radius: *radius, fill: t.text.alpha(0.06) });
                    out.push(Cmd::Stroke { r: r.inset(-1.5), radius: *radius + 1.5, color: Color::grey(0.0, 0.35), width: 1.0 });
                    out.push(Cmd::Stroke { r, radius: *radius, color: ring.alpha(0.95), width: 2.0 });
                }
                Fill::EditFrame(movable) => {
                    // the look cards' ring colour; a dark hairline outside keeps it visible on a bright picture
                    let ring = if t.glows || t.select_inverse { t.text } else { t.accent_fg };
                    out.push(Cmd::Rect { r, radius: *radius, fill: t.text.alpha(0.05) });
                    out.push(Cmd::Stroke { r: r.inset(-1.0), radius: *radius + 1.0, color: Color::grey(0.0, 0.30), width: 1.0 });
                    if *movable {
                        out.push(Cmd::Stroke { r, radius: *radius, color: ring.alpha(0.95), width: 1.5 });
                    } else {
                        out.push(Cmd::Stroke { r, radius: *radius, color: t.text.alpha(0.42), width: 1.0 });
                    }
                }
                Fill::EditGrid => {
                    // (the two halves stop 18 short of the middle: their last lines landing 6 apart read as a double line)
                    // a line every 24 DIPs, counted from each window edge towards the middle, as the snapping
                    // counts (a bar snaps to every 12: on a line or half-way between two). A light line with a dark
                    // one beside it: faint, and seen on a bright and on a dark picture alike.
                    let (light, dark) = (Color::grey(1.0, 0.10), Color::grey(0.0, 0.08));
                    let step = 24.0;
                    let mut d = step;
                    while d <= r.w / 2.0 - 18.0 {
                        for x in [r.x + d, r.r() - d] {
                            out.push(Cmd::Rect { r: Rect::new(x - 0.5, r.y, 1.0, r.h), radius: 0.0, fill: light });
                            out.push(Cmd::Rect { r: Rect::new(x + 0.5, r.y, 1.0, r.h), radius: 0.0, fill: dark });
                        }
                        d += step;
                    }
                    let mut d = step;
                    while d <= r.h / 2.0 - 18.0 {
                        for y in [r.y + d, r.b() - d] {
                            out.push(Cmd::Rect { r: Rect::new(r.x, y - 0.5, r.w, 1.0), radius: 0.0, fill: light });
                            out.push(Cmd::Rect { r: Rect::new(r.x, y + 0.5, r.w, 1.0), radius: 0.0, fill: dark });
                        }
                        d += step;
                    }
                }
                Fill::EditGrip => {
                    let dot = t.text.alpha(0.55);
                    for row in 0..3 {
                        for col in 0..2 {
                            let (cx, cy) = (r.cx() + (col as f32 - 0.5) * 6.0, r.cy() + (row as f32 - 1.0) * 6.0);
                            out.push(Cmd::Rect { r: Rect::new(cx - 1.5, cy - 1.5, 3.0, 3.0), radius: 1.5, fill: dot });
                        }
                    }
                }
                Fill::EditGuide => {
                    // both guide lines, over the whole window but not across a bar: white with a dark hairline on each
                    // side, the same in every look (a line in the look's accent vanished against a sky of that colour)
                    let (gx, gy, holes) = &ui.edit_guides;
                    if gx.is_some() || gy.is_some() {
                        // (one mask per box: two boxes in one mask would cancel where they touch)
                        for h in holes {
                            out.push(Cmd::Holes { bounds: r, holes: vec![(*h, 8.0)] });
                        }
                        let (dark, light) = (Color::grey(0.0, 0.26), Color::grey(1.0, 0.86));
                        if let Some(x) = gx {
                            out.push(Cmd::Rect { r: Rect::new(x - 1.5, r.y, 3.0, r.h), radius: 0.0, fill: dark });
                            out.push(Cmd::Rect { r: Rect::new(x - 0.5, r.y, 1.0, r.h), radius: 0.0, fill: light });
                        }
                        if let Some(y) = gy {
                            out.push(Cmd::Rect { r: Rect::new(r.x, y - 1.5, r.w, 3.0), radius: 0.0, fill: dark });
                            out.push(Cmd::Rect { r: Rect::new(r.x, y - 0.5, r.w, 1.0), radius: 0.0, fill: light });
                        }
                        for _ in holes {
                            out.push(Cmd::Unopacity);
                        }
                    }
                }
                Fill::EditMark => {
                    let ring = if t.glows || t.select_inverse { t.text } else { t.accent_fg };
                    out.push(Cmd::Rect { r: r.inset(-1.0), radius: *radius + 1.0, fill: Color::grey(0.0, 0.35) });
                    out.push(Cmd::Rect { r, radius: *radius, fill: ring });
                }
                Fill::Veil => {
                    // the Glass slider: a photo's blurred copy under the veil (a video is blurred by the compositor)
                    if let Some((img, dst)) = ui.glass.filter(|_| t.frost > 0.002 && ui.video_live.is_none()) {
                        out.push(Cmd::Glass { r, radius: *radius, image: img, image_dst: dst, tint: Color::grey(0.0, 0.0), frost: t.frost });
                    }
                    // the sides: lightly dimmed (the video stays the star)
                    out.push(Cmd::Rect { r, radius: *radius, fill: Color::grey(0.0, VEIL_SIDES) });
                    // behind the settings: darker, with soft edges, so text reads over a white frame (see VEIL_COLUMN)
                    let mut col: Option<Rect> = None;
                    for &ch in &n.children {
                        // (29 Dec 2026, the user: the panel was as wide as the window. The strip at the top that moves the
                        // window, there since 5 Dec, spans all of it and counted as content)
                        if ui.nodes[ch].style.abs.is_some() {
                            continue;
                        }
                        let cr = ui.nodes[ch].rect;
                        if cr.w > 0.0 && cr.h > 0.0 {
                            col = Some(col.map(|c| c.union(&cr)).unwrap_or(cr));
                        }
                    }
                    if let Some(c) = col {
                        // never closer than 10 to the window's sides or into the top bar's islands (small windows)
                        let lim = Rect::new(r.x + 10.0, r.y + ui.menu_top - 4.0, r.w - 20.0, r.h - ui.menu_top - 6.0);
                        let c = Rect::new(c.x - 28.0, c.y - 12.0, c.w + 56.0, c.h + 20.0).intersect(&r).intersect(&lim);
                        let extra = 1.0 - (1.0 - VEIL_COLUMN) / (1.0 - VEIL_SIDES);
                        out.push(Cmd::Glow { r: c, radius: 28.0, size: 36.0, color: Color::grey(0.0, extra) });
                        tinted(out, c, 28.0, extra, page_own(t));
                    }
                }
                // a video plays behind Settings: no picture of our own (it would be a frozen frame); the live video
                // shows through the dark layer, blurred by the compositor in looks with blur (viewer `settings_blur`).
                // Its brightness can change: the layer is set for a bright frame (at least 0.85) to keep 4.5:1.
                Fill::Backdrop if ui.video_live.is_some() => {
                    let dim = crate::theme::settings_dim(t, ui.backdrop_bright.max(0.85));
                    out.push(Cmd::Rect { r, radius: *radius, fill: backdrop_veil(t).alpha(dim) });
                    if let Some(c) = page_own(t) {
                        out.push(Cmd::Rect { r, radius: *radius, fill: c });
                    }
                    backdrop_light(out, t, r);
                }
                Fill::Backdrop => {
                    let dim = crate::theme::settings_dim(t, ui.backdrop_bright);
                    let veil = backdrop_veil(t);
                    match ui.glass {
                        // blur looks: the blurred copy (the bars' frosted copy for now; DIRECTION wants ~60 at full size)
                        Some((img, dst)) if t.glass != Glass::Solid => out.push(Cmd::Glass { r, radius: *radius, image: img, image_dst: dst, tint: veil.alpha(dim), frost: t.frost }),
                        Some((img, dst)) => {
                            out.push(Cmd::Rect { r, radius: *radius, fill: t.window });
                            out.push(Cmd::Clip(r));
                            out.push(Cmd::Image { id: img, dst, opacity: 1.0, sharp: false });
                            out.push(Cmd::Unclip);
                            if t.frost > 0.002 {
                                out.push(Cmd::Glass { r, radius: *radius, image: img, image_dst: dst, tint: Color::grey(0.0, 0.0), frost: t.frost });
                            }
                            out.push(Cmd::Rect { r, radius: *radius, fill: veil.alpha(dim) });
                        }
                        None => out.push(Cmd::Rect { r, radius: *radius, fill: t.window }),
                    }
                    if let Some(c) = page_own(t) {
                        out.push(Cmd::Rect { r, radius: *radius, fill: c });
                    }
                    backdrop_light(out, t, r);
                }
                // clear glass: a faint veil, the picture shows through (the edge and the top light keep its shape)
                Fill::Glass | Fill::GlassBar(_) if t.glass == Glass::Clear => {
                    // the Glass slider: the blurred picture under the faint veil (0 = none; not inside Settings: its page
                    // has the picture under its own dark layer already)
                    let on_page = ui.glass_page.map(|p| ui.alive(p) && ui.within(id, p)).unwrap_or(false);
                    if let Some((img, dst)) = ui.glass.filter(|_| t.frost > 0.002 && !on_page) {
                        out.push(Cmd::Glass { r, radius: *radius, image: img, image_dst: dst, tint: Color::grey(0.0, 0.0), frost: t.frost });
                    }
                    let c = if let Fill::GlassBar(top) = fill { t.bar_own(*top) } else { t.owns(crate::looks::own::FLOAT).then_some(t.surface) };
                    tinted(out, r, *radius, 0.12, c);
                }
                Fill::GlassBar(top) => {
                    let c = t.bar_own(*top).unwrap_or(t.bar_fill);
                    match ui.glass.filter(|_| t.glass == Glass::Frosted) {
                        Some((img, dst)) => out.push(Cmd::Glass { r, radius: *radius, image: img, image_dst: dst, tint: c, frost: t.frost }),
                        None => out.push(Cmd::Rect { r, radius: *radius, fill: c }),
                    }
                }
                Fill::Glass | Fill::Pop => match ui.glass.filter(|_| t.glass == Glass::Frosted) {
                    Some((img, dst)) => out.push(Cmd::Glass { r, radius: *radius, image: img, image_dst: dst, tint: t.surface, frost: t.frost }),
                    None => out.push(Cmd::Rect { r, radius: *radius, fill: t.surface }),
                },
                // Classic bars: at the window's edges in the bar colour, or (floating bars, Clean) a soft shade that
                // starts from that colour and fades towards the picture
                Fill::Bar(top) => {
                    let c = if *top { t.top_bar } else { t.bottom_bar };
                    if c.a > 0.001 {
                        if t.bars_float {
                            let (a, b) = (c, c.alpha(0.0));
                            let stops = if *top { [(0.0, a), (0.5, c.alpha(0.71)), (1.0, b)] } else { [(0.0, b), (0.5, c.alpha(0.71)), (1.0, a)] };
                            out.push(Cmd::VGradient { r, stops });
                        } else {
                            match ui.glass.filter(|_| t.glass == Glass::Frosted && c.a < 0.99) {
                                Some((img, dst)) => out.push(Cmd::Glass { r, radius: *radius, image: img, image_dst: dst, tint: c, frost: t.frost }),
                                None => out.push(Cmd::Rect { r, radius: *radius, fill: c }),
                            }
                        }
                    }
                }
                Fill::Card => out.push(Cmd::Rect { r, radius: *radius, fill: t.card }),
                Fill::Arrow => match ui.glass.filter(|_| t.glass == Glass::Frosted) {
                    Some((img, dst)) => out.push(Cmd::Glass { r, radius: *radius, image: img, image_dst: dst, tint: t.arrow, frost: t.frost }),
                    None => out.push(Cmd::Rect { r, radius: *radius, fill: t.arrow }),
                },
            }
            // glass's bright top line: bars, panes and glass menus
            let glassy = matches!(fill, Fill::Glass | Fill::GlassBar(_) | Fill::Pop | Fill::Arrow | Fill::Card) || (matches!(fill, Fill::Flyout) && t.menu_glass);
            if glassy && t.highlight.a > 0.0 {
                out.push(Cmd::TopLight { r, radius: *radius, color: t.highlight, fade: radius.clamp(8.0, 20.0) });
            }
            if *edge {
                let clear = matches!(fill, Fill::Glass | Fill::GlassBar(_)) && t.glass == Glass::Clear && !t.owns(crate::looks::own::FLOAT_EDGE);
                let ec = match fill {
                    _ if clear => Color::grey(1.0, 0.22),
                    Fill::Pane => t.panel_edge,
                    Fill::Dialog => t.dialog_edge,
                    Fill::Flyout | Fill::FlyoutSolid => t.flyout_edge,
                    Fill::Arrow => t.arrow_edge,
                    Fill::Card => t.card_edge,
                    Fill::Bar(_) => Color::grey(0.0, 0.0),
                    _ => t.surface_edge,
                };
                if ec.a > 0.0 {
                    out.push(Cmd::Stroke { r, radius: *radius, color: ec, width: 1.0 });
                }
            }
        }
        Kind::Label { text: s, role, wrap } => {
            let mut st = role_style(t, *role);
            st.wrap = *wrap;
            // a one-line label cut short by its room ends in "..." (Ink's file name in a narrow window)
            st.ellipsis = !*wrap;
            st.align = (*wrap && ui.centred.contains(&id)) as u8;
            let second = matches!(role, TextRole::Secondary | TextRole::Caption2 | TextRole::OnPicture2 | TextRole::Display2 | TextRole::Display2Small | TextRole::BigIcon);
            let heading = matches!(role, TextRole::Heading | TextRole::HeadingIcon);
            let fg = if *role == TextRole::RowIcon { text2(t) } else { fg };
            let color = if heading { if clear_on(t) && !t.owns(crate::looks::own::HEADING) { text2(t) } else { t.heading } } else if second { text2(t) } else { fg };
            let upper;
            let s = if *role == TextRole::Heading && t.heading_caps > 0.0 {
                upper = s.to_uppercase();
                &upper
            } else {
                s
            };
            // (the file's name squeezed to "p..." between the buttons of a narrow window says nothing: left out)
            if n.drag && !*wrap && r.w < 48.0 && s.chars().count() > 4 {
                let mut free = st;
                free.ellipsis = false;
                if ui.text.layout(s, free, 100_000.0).w > r.w + 0.75 {
                    return;
                }
            }
            let l = ui.text.layout(s, st, r.w + 0.5);
            let (x, y) = (r.x, (r.y + (r.h - l.h) / 2.0).round());
            marks(ui, id, t, &l, x, y, out);
            if matches!(role, TextRole::OnPicture | TextRole::OnPicture2 | TextRole::Display | TextRole::DisplaySmall | TextRole::Display2 | TextRole::Display2Small) {
                // DIRECTION §4: text over the picture gets a soft shadow (0 1 4, black 55%): two offset dark copies
                text(out, &l, x, y + 1.0, Color::grey(0.0, 0.35));
                text(out, &l, x + 0.5, y + 1.5, Color::grey(0.0, 0.25));
            }
            text(out, &l, x, y, color);
        }
        Kind::Button { label, icon, look, toggle, on } => {
            let comp = ui.comp_hover_k(id).is_some();
            let hv = if comp { 0.0 } else { n.hover.get() };
            let pr = n.press.get();
            let is_on = toggle.unwrap_or(false);
            if *look == BtnLook::Link {
                // a quiet link at the end of a description ("... last words  More"): the text in the description's
                // colour, the link word underlined; pointed at, the link word turns the text colour
                let (disp, link) = crate::ui::link_text(label);
                let c2 = text2(t);
                let mut st = crate::ui::role_style(t, TextRole::Secondary);
                st.wrap = true;
                let ll = ui.text.layout(&disp, st, r.w + 0.5);
                let (x, y) = (r.x, r.y.round());
                text(out, &ll, x, y, c2);
                if let Some((s0, n0)) = link {
                    let word: String = String::from_utf16_lossy(&disp.encode_utf16().skip(s0 as usize).take(n0 as usize).collect::<Vec<u16>>());
                    let wl = ui.text.layout(&word, t.body, f32::INFINITY);
                    for (rx, ry, rw, rh) in crate::text::TextSys::range_rects(&ll.layout.0, s0, n0) {
                        if hv > 0.01 {
                            text(out, &wl, x + rx, y + ry, c2.mix(t.text, hv));
                        }
                        let uy = (y + ry + rh - 2.0).round() + 0.5;
                        out.push(Cmd::Line { x0: x + rx, y0: uy, x1: x + rx + rw, y1: uy, color: c2.mix(t.text, hv).alpha(0.55 + 0.45 * hv), width: 1.0 });
                    }
                }
                return;
            }
            // compositor: hover and "on" fills are visuals of their own (ui.rs `hover_msgs`); the icon colour switches at once
            let (onv, on_fg) = if comp { (0.0, if is_on { 1.0 } else { 0.0 }) } else { let v = on.get(); (v, v) };
            let rad = match look {
                BtnLook::Caption | BtnLook::CaptionClose => 0.0,
                _ if t.pills => r.h.min(r.w) / 2.0,
                _ => t.r_small,
            };
            let mut fgc = fg;
            match look {
                BtnLook::Subtle | BtnLook::Caption | BtnLook::Link => {
                    // bar buttons: the look's button colour, brighter when pointed at (Midnight: grey -> white)
                    if enabled {
                        fgc = t.control_text.mix(t.control_hover_text, hv);
                    } else {
                        // (never brighter than an available one: Midnight's buttons are grey, its "off" grey is not
                        // darker than that)
                        fgc = t.control_text.alpha(t.control_text.a * 0.36);
                    }
                    let hc = if *look == BtnLook::Caption { t.caption_hover } else { t.hover };
                    let a = hc.a * hv * (1.0 - 0.45 * pr) + hc.a.max(0.05) * 1.4 * onv;
                    if a > 0.001 {
                        out.push(Cmd::Rect { r, radius: rad, fill: hc.alpha(a / hc.a.max(0.001)) });
                    }
                    if pr > 0.0 {
                        fgc = fgc.mix(t.text2, pr);
                    }
                    if is_on || on_fg > 0.0 {
                        let mut acc = t.accent_fg;
                        if !label.is_empty() {
                            // words need more than a sign does: the accent, towards the text colour until it reads
                            // (4.5:1 on its own fill; practice's "Slower" was 2.2:1 in Liquid Glass dark)
                            let under = crate::theme::over(t.flyout, Color { a: 1.0, ..t.window });
                            let under = crate::theme::over(hc.alpha(hc.a.max(0.05) * 1.4 / hc.a.max(0.001)), under);
                            if let Some(k) = (0..=10).map(|k| k as f32 / 10.0).find(|&k| crate::theme::contrast(t.accent_fg.mix(t.text, k), under) >= 4.6) {
                                acc = acc.mix(t.text, k);
                            }
                        }
                        fgc = fgc.mix(acc, on_fg);
                    }
                }
                BtnLook::CaptionClose => {
                    let red = t.close_hover;
                    if enabled {
                        fgc = t.control_text.mix(t.control_hover_text, hv);
                    }
                    if hv > 0.001 {
                        out.push(Cmd::Rect { r, radius: 0.0, fill: red.alpha(hv * (1.0 - 0.15 * pr)) });
                        fgc = fgc.mix(Color::grey(1.0, 1.0), hv);
                    }
                }
                BtnLook::Standard => {
                    let base = t.control.mix(t.control.alpha(1.0).mix(t.text, 0.0), 0.0);
                    out.push(Cmd::Rect { r, radius: rad, fill: base });
                    if hv > 0.001 {
                        out.push(Cmd::Rect { r, radius: rad, fill: t.hover.alpha(0.5 * hv) });
                    }
                    // looks with flat, edgeless controls (Clean, Midnight, Custom looks on them): 1.x's outlined
                    // button (OutlineEdge), else a button reads as plain text
                    let edge = if t.control_edge.a < 0.05 && t.control.a < 0.05 { t.outline_edge } else { t.control_edge };
                    out.push(Cmd::Stroke { r, radius: rad, color: edge, width: 1.0 });
                    fgc = fgc.mix(t.text2, pr);
                }
                // the big play button in the middle has the light: the bar's own is a quiet round one meanwhile
                _ if ui.no_glow == Some(id) => {
                    let d = r.w.min(r.h);
                    let q = Rect::new(r.cx() - d / 2.0, r.cy() - d / 2.0, d, d);
                    out.push(Cmd::Rect { r: q, radius: d / 2.0, fill: t.text.alpha(0.08 + 0.07 * hv + 0.03 * pr) });
                    out.push(Cmd::Stroke { r: q, radius: d / 2.0, color: t.text.alpha(0.16), width: 1.0 });
                    fgc = t.text;
                }
                BtnLook::Halo => {
                    // DIRECTION.md §3: sizes are for a 64 px button, scaled to this one
                    let (cx, cy, d) = (r.cx(), r.cy(), r.w.min(r.h));
                    let (k, rb) = (d / 64.0, d / 2.0);
                    // (off, for a file that can't be played: no glow, a faint disc)
                    let dim = if enabled { 1.0 } else { 0.3 };
                    let g = (1.0 - 0.4 * pr) * t.glow * if enabled { 1.0 } else { 0.0 }; // the glow dims while pressed; setting Off/Soft/Full
                    let ro = rb + 80.0 * k;
                    let w = |a: f32| Color::grey(1.0, a);
                    out.push(Cmd::Radial { cx, cy, r: ro, oy: 0.0, stops: [(rb / ro, w(0.38 * g)), ((rb + 28.0 * k) / ro, w(0.13 * g)), (1.0, w(0.0))] });
                    let ring = |q: f32| Rect::new(cx - q, cy - q, 2.0 * q, 2.0 * q);
                    let s = (9.0 * k).max(5.0) / 9.0; // socket, inside out: 1 px black 35%, 7 px black 38%, 1 px white 10%
                    out.push(Cmd::Stroke { r: ring(rb + 9.0 * s), radius: rb + 9.0 * s, color: w(0.10), width: 1.0 });
                    out.push(Cmd::Stroke { r: ring(rb + 8.0 * s), radius: rb + 8.0 * s, color: Color::grey(0.0, 0.38), width: 7.0 * s });
                    out.push(Cmd::Stroke { r: ring(rb + 1.0), radius: rb + 1.0, color: Color::grey(0.0, 0.35), width: 1.0 });
                    out.push(Cmd::Radial { cx, cy, r: rb, oy: 0.4, stops: [(0.0, Color::hex(0xFFFFFF).alpha(dim)), (0.7, Color::hex(0xD6D6D6).alpha(dim)), (1.0, Color::hex(0xC4C4C4).alpha(dim))] });
                    fgc = Color::hex(0x111111).alpha(if enabled { 1.0 } else { 0.6 });
                }
                BtnLook::Disc => {
                    let (cx, cy, d) = (r.cx(), r.cy(), r.w.min(r.h));
                    let q = Rect::new(cx - d / 2.0, cy - d / 2.0, d, d);
                    out.push(Cmd::Shadow { r: q, radius: d / 2.0, size: 18.0, color: Color::grey(0.0, 0.45) });
                    out.push(Cmd::Ellipse { cx, cy, rx: d / 2.0, ry: d / 2.0, fill: t.accent.mix(Color::hex(0xFFFFFF), 0.6 * hv) });
                    out.push(Cmd::Stroke { r: q.inset(-1.0), radius: d / 2.0 + 1.0, color: Color::grey(0.0, 0.35), width: 1.0 });
                    fgc = t.on_accent;
                }
                BtnLook::Orb => {
                    // Liquid Glass's main button: a round piece of brighter frosted glass with a bright rim and a soft
                    // shadow; it lifts when pointed at and dims a little when pressed
                    let (cx, cy, d) = (r.cx(), r.cy(), r.w.min(r.h));
                    let q = Rect::new(cx - d / 2.0, cy - d / 2.0, d, d);
                    out.push(Cmd::Shadow { r: q, radius: d / 2.0, size: 16.0, color: Color::grey(0.0, if t.dark { 0.35 } else { 0.18 }) });
                    // dark: a dark-tinted glass (white 24% over a yellow frame left the white play sign at ~2:1); the
                    // tint keeps 3:1 for the sign over a pure white frame
                    let tint = if t.dark { Color::rgba(0.07, 0.07, 0.09, 0.52 - 0.08 * hv + 0.06 * pr) } else { Color::grey(1.0, 0.72 + 0.12 * hv - 0.1 * pr) };
                    match ui.glass.filter(|_| t.glass == Glass::Frosted) {
                        Some((img, dst)) => out.push(Cmd::Glass { r: q, radius: d / 2.0, image: img, image_dst: dst, tint, frost: t.frost }),
                        None => out.push(Cmd::Ellipse { cx, cy, rx: d / 2.0, ry: d / 2.0, fill: tint.alpha(1.6) }),
                    }
                    out.push(Cmd::TopLight { r: q, radius: d / 2.0, color: Color::grey(1.0, if t.dark { 0.45 } else { 0.95 }), fade: d * 0.4 });
                    out.push(Cmd::Stroke { r: q, radius: d / 2.0, color: t.center_edge, width: 1.0 });
                    fgc = t.text;
                }
                // disabled: Fluent's AccentFillColorDisabled / TextOnAccentFillColorDisabled (a white accent kept its
                // fill with pale text: an unreadable white block, 9 Dec 2026)
                BtnLook::Accent if !enabled => {
                    out.push(Cmd::Rect { r, radius: rad, fill: if t.dark { Color::grey(1.0, 0.16) } else { Color::grey(0.0, 0.22) } });
                    fgc = if t.dark { Color::grey(1.0, 0.53) } else { Color::grey(1.0, 1.0) };
                }
                BtnLook::Accent => {
                    let k = if t.dark { Color::grey(0.0, 1.0) } else { Color::grey(1.0, 1.0) };
                    let fill = t.fill_accent.mix(k, 0.10 * hv + 0.12 * pr);
                    out.push(Cmd::Rect { r, radius: rad, fill });
                    fgc = if enabled { t.on_fill_accent.mix(t.on_fill_accent.alpha(0.8), pr) } else { t.text_off };
                }
            }
            if let Some(num) = label.strip_prefix('\u{1}') {
                // a skip button: the seconds sit inside its circle
                if let Some(g) = icon {
                    // like 1.31.1 (FEATURES: SkipNumber): the circle ~0.21 of the button, the seconds bold with a digit
                    // height of 0.9 of the circle's radius, centred by the digits themselves (not the text line),
                    // two digits narrowed (to 0.8 at most) so they never touch the circle
                    let il = ui.text.layout(&g.to_string(), t.icon, f32::INFINITY);
                    let size = (0.21 * r.w.min(r.h) * 24.0 / 8.5).max(il.size + 2.0);
                    let rad = 8.5 / 24.0 * size;
                    // the line icon in every look (Segoe's glyphs at these codes are track buttons, not circles)
                    match crate::icons::index(*g) {
                        Some(idx) => out.push(Cmd::Icon { idx, cx: r.cx(), cy: r.cy(), size, color: fgc }),
                        None => centered(out, &il, r, fgc),
                    }
                    if !num.is_empty() {
                        const CAP: f32 = 0.71; // digit height of Inter / Segoe UI, of the font size
                        let mut st = t.caption;
                        st.weight = 700;
                        st.tnum = true;
                        st.size = 0.9 * rad / CAP;
                        let mut nl = ui.text.layout(num, st, f32::INFINITY);
                        let widest = 1.2 * rad;
                        let mut kx = 1.0;
                        if nl.w > widest {
                            kx = (widest / nl.w).max(0.8);
                            if nl.w * kx > widest {
                                st.size *= widest / (nl.w * kx);
                                nl = ui.text.layout(num, st, f32::INFINITY);
                            }
                        }
                        let cap = CAP * st.size;
                        let (x, y) = (r.cx() - nl.w / 2.0, r.cy() - (nl.baseline - cap / 2.0));
                        if kx < 1.0 {
                            out.push(Cmd::Transform([kx, 0.0, 0.0, 1.0, r.cx() * (1.0 - kx), 0.0]));
                        }
                        text(out, &nl, x, y, fgc);
                        if kx < 1.0 {
                            out.push(Cmd::Untransform);
                        }
                    }
                }
                return;
            }
            let has_label = !label.is_empty();
            let il = icon.map(|g| ui.text.layout(&g.to_string(), if has_label { t.icon } else { t.icon }, f32::INFINITY));
            if has_label {
                // 2.0.0 (final check): the side padding gives way before the words do: a label is cut with "..." only
                // when it would come within 6 px of the button's edges (it was cut 12 px from them, so "-0.1" on a
                // small button read "-..."; `--btn-pad-old` = before)
                let side = if crate::util::flag("--btn-pad-old") { 24.0 } else { 12.0 };
                let ll = ui.text.layout(label, t.body, (r.w - side - if il.is_some() { 24.0 } else { 0.0 }).max(0.0));
                let total = ll.w + il.as_ref().map(|i| i.w + 8.0).unwrap_or(0.0);
                let mut x = (r.x + (r.w - total) / 2.0).round();
                if *look == BtnLook::Subtle {
                    x = (r.x + 12.0).max(x.min(r.x + 12.0));
                }
                // a drop-down chevron goes after the label ("Open with ⌄"), any other icon before it
                let after = *icon == Some('\u{E70D}');
                if let Some(i) = il.as_ref().filter(|_| !after) {
                    text(out, i, x, (r.y + (r.h - i.h) / 2.0).round(), fgc);
                    x += i.w + 8.0;
                }
                text(out, &ll, x, (r.y + (r.h - ll.h) / 2.0).round(), fgc);
                if let Some(i) = il.as_ref().filter(|_| after) {
                    text(out, i, x + ll.w + 6.0, (r.y + (r.h - i.h) / 2.0).round(), fgc.alpha(0.8));
                }
            } else if let Some(i) = &il {
                let swap = ui.icon_swap.iter().find(|(s, _, a)| *s == id && a.peek() < 1.0).map(|(_, g, a)| (*g, a.get()));
                match swap {
                    Some((old, k)) => {
                        // 1.x's play / pause morph: the old sign shrinks and fades, the new one grows in (Reduced
                        // animations: a plain crossfade); at the end the new sign is drawn exactly as when still
                        let full = t.motion.mode == crate::theme::MotionMode::Full;
                        let ol = ui.text.layout(&old.to_string(), t.icon, f32::INFINITY);
                        for (l, a, s) in [(&ol, 1.0 - k, 1.0 - 0.4 * k), (i, k, 0.6 + 0.4 * k)] {
                            if full {
                                out.push(Cmd::Transform(scale_about(s, r.cx(), r.cy())));
                            }
                            centered(out, l, r, fgc.alpha(fgc.a * a));
                            if full {
                                out.push(Cmd::Untransform);
                            }
                        }
                    }
                    None => centered(out, i, r, fgc),
                }
            }
        }
        Kind::Slider { min, max, shown, thumb, .. } if ui.edge.as_ref().map(|e| e.0) == Some(id) => {
            let f = if max > min { ((shown.get() - min) / (max - min)).clamp(0.0, 1.0) } else { 0.0 };
            edge_seek(ui, id, r, f, n.hover.get().max(thumb.get()), enabled, out);
        }
        Kind::Slider { min, max, shown, thumb, .. } => {
            let v = shown.get();
            let th = thumb.get();
            let hv = n.hover.get();
            let f = if max > min { ((v - min) / (max - min)).clamp(0.0, 1.0) } else { 0.0 };
            let (x0, x1, cy) = (r.x + 10.0, r.r() - 10.0, r.cy());
            let tx = x0 + (x1 - x0) * f;
            // (the video's time bar: its line grows from 4 to 6 when pointed at or held)
            let lh = if ui.seek == Some(id) && enabled { 4.0 + 2.0 * hv.max(th).clamp(0.0, 1.0) } else { 4.0 };
            let (ly, lr) = (cy - lh / 2.0, lh / 2.0);
            let parts = seek_parts(ui, id, x0, x1);
            line_parts(out, &parts, x0, x1, ly, lh, t.track);
            // A-B loop: a soft band between A and B with a short upright mark at each end (A alone: its mark)
            if let Some((_, a, b)) = ui.ab_band.as_ref().filter(|(ids, ..)| ids.contains(&id)) {
                let xa = x0 + (x1 - x0) * a.clamp(0.0, 1.0);
                if let Some(b) = b {
                    let xb = x0 + (x1 - x0) * b.clamp(0.0, 1.0);
                    out.push(Cmd::Rect { r: Rect::new(xa, cy - 4.0, (xb - xa).max(2.0), 8.0), radius: 4.0, fill: t.loop_fill });
                    out.push(Cmd::Rect { r: Rect::new((xb - 1.0).round(), cy - 7.0, 2.0, 14.0), radius: 1.0, fill: t.loop_edge });
                }
                out.push(Cmd::Rect { r: Rect::new((xa - 1.0).round(), cy - 7.0, 2.0, 14.0), radius: 1.0, fill: t.loop_edge });
            }
            let halo = t.slider == SliderStyle::Glow && enabled;
            let gk = t.glow;
            if halo && tx > x0 + 1.0 {
                // Halo: the played part and the thumb give off white light (10 px at 50%)
                out.push(Cmd::Glow { r: Rect::new(x0, ly, tx - x0, lh), radius: lr, size: 10.0, color: Color::grey(1.0, 0.5 * gk) });
            }
            line_parts(out, &parts, x0, tx, ly, lh, if enabled { t.accent_fg } else { t.text_off });
            if halo {
                out.push(Cmd::Glow { r: Rect::new(tx - 6.0, cy - 6.0, 12.0, 12.0), radius: 6.0, size: 8.0, color: Color::grey(1.0, 0.45 * gk) });
            }
            if halo {
                // Halo thumb: a plain 12 px white dot (grows a little when pointed at, shrinks when held)
                let rin = 6.0 + 1.0 * hv - 1.0 * th;
                // (`accent_fg`: the accent, or the text colour where the accent hides on the window: a black accent
                // knob was invisible on its dark bars, seen by a reviewer on 30 Nov 2026)
                out.push(Cmd::Ellipse { cx: tx, cy, rx: rin, ry: rin, fill: if enabled { t.accent_fg } else { t.text_off } });
                return;
            }
            if t.slider == SliderStyle::Dot {
                // a plain dot in the knob colour with a hairline edge (Liquid Glass, Ink-like looks)
                let rin = 7.0 + 1.0 * hv - 1.0 * th;
                out.push(Cmd::Shadow { r: Rect::new(tx - rin, cy - rin, 2.0 * rin, 2.0 * rin), radius: rin, size: 6.0, color: Color::grey(0.0, 0.25) });
                out.push(Cmd::Ellipse { cx: tx, cy, rx: rin, ry: rin, fill: if enabled { t.thumb } else { t.text_off } });
                if t.thumb_edge.a > 0.0 {
                    out.push(Cmd::Stroke { r: Rect::new(tx - rin, cy - rin, 2.0 * rin, 2.0 * rin), radius: rin, color: t.thumb_edge, width: 1.0 });
                }
                return;
            }
            // Windows 11: a ring in the knob colour (with its edge) around an accent dot
            out.push(Cmd::Ellipse { cx: tx, cy, rx: 10.0, ry: 10.0, fill: t.thumb });
            if t.thumb_edge.a > 0.0 {
                out.push(Cmd::Stroke { r: Rect::new(tx - 10.0, cy - 10.0, 20.0, 20.0), radius: 10.0, color: t.thumb_edge, width: 1.0 });
            }
            let rin = 6.0 + 1.0 * hv - 1.5 * th;
            out.push(Cmd::Ellipse { cx: tx, cy, rx: rin, ry: rin, fill: if enabled { t.accent } else { t.text_off } });
        }
        Kind::Switch { on, label, knob } => {
            let k = knob.get();
            let kc = k.clamp(0.0, 1.0);
            let comp = ui.comp_switch(id);
            let (hv, pr) = if comp { (0.0, 0.0) } else { (n.hover.get(), n.press.get()) };
            let (sw, sh) = (t.switch_w, t.switch_h);
            let tr = Rect::new(r.x, (r.cy() - sh / 2.0).round(), sw, sh);
            let rad = sh / 2.0;
            // off look per theme: neutral = outline + grey knob; Halo = white 16% track + white knob;
            // Ink = 1.5 px #6A6A6A outline + #9A9A9A knob. On: accent track, on_accent knob (crossfade follows the knob).
            let (off_fill, off_edge, edge_w, off_knob) = switch_off_look(t);
            // compositor switches: track and knob are visuals of their own (ui.rs `switch_msgs`), only the label here
            let sq = if t.motion.moves() && !comp { 1.0 - (1.0 - t.motion.squish) * pr } else { 1.0 };
            if sq != 1.0 {
                out.push(Cmd::Transform(scale_about(sq, tr.cx(), tr.cy())));
            }
            if kc < 1.0 && !comp {
                let f = off_fill.mix(t.hover.alpha(1.0 + off_fill.a), hv);
                if f.a > 0.001 {
                    out.push(Cmd::Rect { r: tr, radius: rad, fill: f.alpha(1.0 - kc) });
                }
                if off_edge.a > 0.0 {
                    out.push(Cmd::Stroke { r: tr, radius: rad, color: off_edge.alpha(1.0 - kc), width: edge_w });
                }
            }
            if kc > 0.0 && !comp {
                let kk = if t.dark { Color::grey(0.0, 1.0) } else { Color::grey(1.0, 1.0) };
                out.push(Cmd::Rect { r: tr, radius: rad, fill: t.fill_accent.mix(kk, 0.08 * hv).alpha(kc) });
            }
            let d = sh - 8.0 + 2.0 * hv;
            let wv = d + 5.0 * pr;
            let cx = tr.x + rad + (sw - sh) * k;
            let kcol = off_knob.mix(knob_on(t), kc);
            let x = (cx - wv / 2.0).clamp_ok(tr.x + 3.0, tr.r() - 3.0 - wv);
            if !comp {
                out.push(Cmd::Rect { r: Rect::new(x, tr.cy() - d / 2.0, wv, d), radius: d / 2.0, fill: kcol });
            }
            if sq != 1.0 {
                out.push(Cmd::Untransform);
            }
            let _ = on;
            if !label.is_empty() {
                let l = ui.text.layout(label, t.body, (r.w - sw - 12.0).max(0.0));
                let (lx, ly) = (r.x + sw + 12.0, (r.y + (r.h - l.h) / 2.0).round());
                marks(ui, id, t, &l, lx, ly, out);
                text(out, &l, lx, ly, fg);
            }
        }
        Kind::TextBox(_) => {
            let focused = ui.focus == Some(id);
            let th = ui.theme.clone();
            let hv = n.hover.get();
            let ch = ui.lit(id, 0).0;
            if let Kind::TextBox(tb) = &mut ui.nodes[id].kind {
                tb.paint(&mut ui.text, &th, r, focused, enabled, hv, ch, out);
            }
        }
        Kind::Scroll(_) => {}
        Kind::List { items, icons, row, rail, sel, hot, sel_y, hot_y, scroll } => {
            let (row, rail) = (*row, *rail);
            let off = scroll.offset.get();
            out.push(Cmd::Clip(r));
            let sy = sel_y.get();
            let hy = hot_y.get();
            let hv = n.hover.get();
            let inset = if rail { 0.0 } else { 4.0 };
            let rad = if rail && t.pills { (row - 4.0) / 2.0 } else { t.r_item };
            let item = |y: f32| Rect::new(r.x + inset, r.y + y - off + 2.0, r.w - 2.0 * inset, row - 4.0);
            // (the pointer left: the light fades where it was, it doesn't vanish)
            let on = hot.or_else(|| (n.hover.target() == 0.0).then(|| (hy / row).round().max(0.0) as usize));
            if on.is_some() && hv > 0.001 && !(t.select_inverse && on == *sel) {
                out.push(Cmd::Rect { r: item(hy), radius: rad, fill: t.hover.alpha(hv) });
            }
            if sel.is_some() {
                let rr = item(sy);
                let fill = if t.select_inverse { t.text } else if rail && !t.rail_bar { t.nav_sel } else { t.hover };
                out.push(Cmd::Rect { r: rr, radius: rad, fill });
                if t.rail_bar {
                    out.push(Cmd::Rect { r: Rect::new(rr.x, rr.cy() - 8.0, 3.0, 16.0), radius: 1.5, fill: t.accent_fg });
                }
            }
            let first = (off / row).floor().max(0.0) as usize;
            let last = (((off + r.h) / row).ceil() as usize).min(items.len());
            let items: Vec<String> = items.get(first..last).map(|s| s.to_vec()).unwrap_or_default();
            let icons = icons.clone();
            let has_icons = !icons.is_empty();
            let cur = *sel;
            for (k, it) in items.iter().enumerate() {
                let i = first + k;
                let y = r.y + i as f32 * row - off;
                // the label under the sliding inverse fill turns window-coloured
                let under = if cur.is_some() { (1.0 - (sy - i as f32 * row).abs() / row).clamp(0.0, 1.0) } else { 0.0 };
                let col = if t.select_inverse { fg.mix(t.window, under) } else { fg };
                let mut x = r.x + if rail { 14.0 } else { 16.0 };
                if rail && r.w < crate::ui::ICON_RAIL {
                    // icon-only rail: the icon in the middle of its row, no label
                    if let Some(g) = icons.get(i) {
                        let l = ui.text.layout(&g.to_string(), t.icon, f32::INFINITY);
                        text(out, &l, (r.cx() - l.w / 2.0).round(), (y + (row - l.h) / 2.0).round(), col);
                    }
                    continue;
                }
                if let Some(g) = icons.get(i) {
                    let l = ui.text.layout(&g.to_string(), t.icon, f32::INFINITY);
                    text(out, &l, x, (y + (row - l.h) / 2.0).round(), col);
                }
                if has_icons {
                    x += 28.0;
                }
                if let (false, Some((time, words))) = (rail, it.split_once('\t')) {
                    // a timed row (the subtitle editor): the time in its own column, the text on up to two lines,
                    // "(empty)" quiet
                    let tl = ui.text.layout(time, t.caption, f32::INFINITY);
                    let tw = 62.0;
                    let tx = x - 6.0;
                    let ww = (r.r() - 14.0 - tx - tw).max(20.0);
                    let mut st = t.body;
                    st.size = 13.0;
                    st.wrap = true;
                    st.ellipsis = false;
                    let shown = if words.is_empty() { fvlang::t("sub.emptyLine").to_string() } else { ui.text.fit_lines(words, st, ww, 2) };
                    let l = ui.text.layout(&shown, st, ww);
                    text(out, &tl, tx, (y + (row - l.h.max(tl.h)) / 2.0 + 1.0).round(), if t.select_inverse { col } else { t.text2 });
                    text(out, &l, tx + tw, (y + (row - l.h) / 2.0).round(), if words.is_empty() && !t.select_inverse { t.text2 } else { col });
                    continue;
                }
                let st = if rail && !t.rail_bar && cur == Some(i) { t.body_strong } else { t.body };
                let l = ui.text.layout(it, st, (r.r() - 12.0 - x).max(0.0));
                text(out, &l, x, (y + (row - l.h) / 2.0).round(), col);
            }
            out.push(Cmd::Unclip);
            scroll_bar(ui, id, out);
        }
        Kind::Menu { items, hot, hot_y, scroll, .. } => {
            let rad = t.r_menu;
            if clear_on(t) {
                clear_card(out, t, r, rad, ui.glass, (crate::looks::own::MENU, t.flyout), (crate::looks::own::MENU_EDGE, t.flyout_edge));
            } else {
                out.push(Cmd::Shadow { r, radius: rad, size: 22.0, color: t.shadow });
                match ui.glass.filter(|_| t.menu_glass && t.glass == Glass::Frosted) {
                    Some((img, dst)) => out.push(Cmd::Glass { r, radius: rad, image: img, image_dst: dst, tint: t.flyout, frost: t.frost }),
                    None => out.push(Cmd::Rect { r, radius: rad, fill: t.flyout }),
                }
                out.push(Cmd::Stroke { r, radius: rad, color: t.flyout_edge, width: 1.0 });
            }
            let (pad, ih) = (t.menu_pad, t.item_h);
            let iv = if pad < 6.0 { 2.0 } else { 0.0 };
            let inv = t.select_inverse;
            // a menu taller than the window scrolls: its content moves up by the scroll offset, clipped to the menu
            let so = scroll.offset.get();
            let smax = scroll.max;
            // rows fade out at an edge while more is that way (like Settings' lists), so a cut row reads as "more"
            out.push(Cmd::FadeClip { r: r.inset(1.0), top: so.clamp(0.0, 20.0), bottom: (smax - so).clamp(0.0, 20.0) });
            let hy = hot_y.get() - so;
            if hot.is_some() {
                out.push(Cmd::Rect { r: Rect::new(r.x + pad, hy + iv, r.w - 2.0 * pad, ih - 2.0 * iv), radius: t.r_item, fill: if inv { t.text } else { t.menu_hover } });
            }
            let hot_on = hot.is_some();
            let icons = items.iter().any(|i| i.icon.is_some());
            let checks = items.iter().any(|i| matches!(i.kind, ItemKind::Check(_)));
            let items = items.clone();
            let mut y = r.y + pad - so;
            for it in &items {
                let h = it.height(ih);
                let under = if hot_on && inv && it.enabled { (1.0 - (hy - y).abs() / ih).clamp(0.0, 1.0) } else { 0.0 };
                let c = if it.enabled { t.text } else if clear_on(t) { t.text.alpha(0.58) } else { t.text_off }.mix(t.window, under);
                let c2 = text2(t).mix(t.window, under);
                match it.kind {
                    ItemKind::Separator => {
                        let si = if pad >= 6.0 { pad + 4.0 } else { 0.0 };
                        out.push(Cmd::Rect { r: Rect::new(r.x + si, (y + 4.0).round(), r.w - 2.0 * si, 1.0), radius: 0.0, fill: t.flyout_edge });
                    }
                    ItemKind::Heading => {
                        // Halo / Ink: 11 px capitals, spaced out (DIRECTION.md menus)
                        let caps = t.heading_caps > 0.0;
                        let (label, mut st) = if caps { (it.label.to_uppercase(), t.caption) } else { (it.label.clone(), t.caption) };
                        if caps {
                            st.size = 11.0;
                            st.spacing = t.heading_caps;
                        }
                        let col = if clear_on(t) && !t.owns(crate::looks::own::HEADING) { text2(t) } else { t.heading };
                        let l = ui.text.layout(&label, st, r.w - 2.0 * pad - 16.0);
                        text(out, &l, r.x + pad + 8.0, (y + h - l.h - 4.0).round(), col);
                    }
                    _ => {
                        let mut x = r.x + pad + 8.0;
                        let cy = y + h / 2.0;
                        // columns: icon, label, shortcut (right-aligned), check (16 px, last); the icon stays when checked
                        if let Some(g) = it.icon {
                            let l = ui.text.layout(&g.to_string(), t.icon, f32::INFINITY);
                            text(out, &l, x, (cy - l.h / 2.0).round(), c);
                        }
                        if icons {
                            x += 28.0;
                        }
                        let mut rr = r.r() - pad - 8.0;
                        if let ItemKind::Pair(ch) = &it.kind {
                            // small buttons at the right (1.x's Make smoother [2x] [4x]). 4d: filled with a black
                            // accent they were heavy solid black pills: now the menu's own light chips (the key labels'
                            // "Ctrl+T" style: the menu's text colour at low strength, a faint edge), the one under the
                            // pointer lit; never the accent, so readable in every look
                            let rects = crate::ui::pair_rects(Rect::new(r.x, y, r.w, h), pad, ch.len());
                            for (b, (choice, l)) in rects.iter().zip(ch.iter()) {
                                let over = ui.lit(id, *choice).0;
                                let rad = 6.0f32.min(b.h / 2.0);
                                let base = if t.chip.a > 0.0 { t.chip } else { c.alpha(0.07) };
                                out.push(Cmd::Rect { r: *b, radius: rad, fill: base });
                                if over > 0.001 {
                                    out.push(Cmd::Rect { r: *b, radius: rad, fill: c.alpha(0.14 * over) });
                                }
                                let edge = if t.chip_edge.a > 0.0 { t.chip_edge } else { c.alpha(0.22) }.mix(c.alpha(0.55), over);
                                out.push(Cmd::Stroke { r: b.inset(0.5), radius: rad, color: edge, width: 1.0 });
                                let mut st = t.caption;
                                st.weight = 600;
                                let ll = ui.text.layout(l, st, f32::INFINITY);
                                text(out, &ll, (b.cx() - ll.w / 2.0).round(), (b.cy() - ll.h / 2.0).round(), if it.enabled { c } else { t.text_off });
                            }
                            rr = rects.first().map(|b| b.x - 12.0).unwrap_or(rr);
                        } else if matches!(it.kind, ItemKind::Sub(_)) {
                            // a side menu: a small chevron at the right edge
                            let l = ui.text.layout("\u{E76C}", t.icon_small, f32::INFINITY);
                            text(out, &l, (rr - l.w + 2.0).round(), (cy - l.h / 2.0).round(), c2);
                            rr -= 20.0;
                        } else if checks {
                            if it.kind == ItemKind::Check(true) {
                                let l = ui.text.layout("\u{E73E}", t.icon_small, f32::INFINITY);
                                text(out, &l, (rr - 8.0 - l.w / 2.0).round(), (cy - l.h / 2.0).round(), c);
                            }
                            rr -= 16.0 + 8.0;
                        }
                        if !it.key.is_empty() {
                            let k = ui.text.layout(&it.key, t.caption, f32::INFINITY);
                            let chip = t.chip.a > 0.0 || t.chip_edge.a > 0.0;
                            // a one-character key ("," "." "[") gets a square-ish chip, not a sliver
                            let cw = if chip { (k.w + 12.0).max(22.0) } else { k.w };
                            if chip {
                                let cr = Rect::new((rr - cw).round(), (cy - 10.0).round(), cw.ceil(), 20.0);
                                if t.chip.a > 0.0 {
                                    out.push(Cmd::Rect { r: cr, radius: 6.0, fill: t.chip });
                                }
                                if t.chip_edge.a > 0.0 {
                                    out.push(Cmd::Stroke { r: cr, radius: 6.0, color: t.chip_edge.mix(Color::grey(0.0, 0.35), under), width: 1.0 });
                                }
                            }
                            text(out, &k, (rr - cw / 2.0 - k.w / 2.0).round(), (cy - k.h / 2.0).round(), c2);
                            rr -= cw + 12.0;
                        }
                        let l = ui.text.layout(&it.label, t.body, (rr - x).max(0.0));
                        text(out, &l, x, (cy - l.h / 2.0).round(), c);
                    }
                }
                y += h;
            }
            out.push(Cmd::Unopacity);
            // a small arrow at a cut edge says "more this way" (three test users missed the fade alone; 19 Dec 2026)
            let (up, down) = crate::ui::menu_more(so, smax);
            for (on, glyph, cy) in [(up, "\u{E70E}", r.y + 9.0), (down, "\u{E70D}", r.b() - 9.0)] {
                if on > 0.0 {
                    let l = ui.text.layout(glyph, t.icon_small, f32::INFINITY);
                    let pill = Rect::new((r.cx() - 18.0).round(), (cy - 7.0).round(), 36.0, 14.0);
                    out.push(Cmd::Rect { r: pill, radius: 7.0, fill: t.flyout.alpha(0.92 * on) });
                    text(out, &l, (r.cx() - l.w / 2.0).round(), (cy - l.h / 2.0).round(), text2(t).alpha(on));
                }
            }
        }
        Kind::Dropdown { options, sel } => {
            let hv = if ui.comp_hover_k(id).is_some() { 0.0 } else { n.hover.get() };
            let rad = if t.pills { r.h / 2.0 } else { t.r_small };
            if !t.outlined {
                out.push(Cmd::Rect { r, radius: rad, fill: t.control });
            }
            if hv > 0.001 {
                out.push(Cmd::Rect { r, radius: rad, fill: t.hover.alpha(0.7 * hv) });
            }
            out.push(Cmd::Stroke { r, radius: rad, color: t.control_edge, width: 1.0 });
            let px = if t.pills { 16.0 } else { 12.0 };
            let chev = ui.text.layout("\u{E70D}", t.icon_small, f32::INFINITY);
            text(out, &chev, (r.r() - px - chev.w + 2.0).round(), (r.y + (r.h - chev.h) / 2.0).round(), t.text2);
            let s = options.get(*sel).cloned().unwrap_or_default();
            let l = ui.text.layout(&s, t.body, (r.w - 2.0 * px - chev.w - 8.0).max(0.0));
            text(out, &l, r.x + px, (r.y + (r.h - l.h) / 2.0).round(), fg);
        }
        Kind::Segmented { options, sel_x, .. } => {
            let hv = if ui.comp_hover_k(id).is_some() { 0.0 } else { n.hover.get() };
            let nn = options.len().max(1) as f32;
            let rad = if t.pills { r.h / 2.0 } else { t.r_small };
            if !t.outlined {
                out.push(Cmd::Rect { r, radius: rad, fill: t.control });
            }
            if hv > 0.001 {
                out.push(Cmd::Rect { r, radius: rad, fill: t.hover.alpha(0.4 * hv) });
            }
            out.push(Cmd::Stroke { r, radius: rad, color: t.control_edge, width: 1.0 });
            let sw = (r.w - 6.0) / nn;
            let sx = sel_x.get();
            let pr = Rect::new(r.x + 3.0 + sx * sw, r.y + 3.0, sw, r.h - 6.0);
            out.push(Cmd::Rect { r: pr, radius: (rad - 3.0).max(2.0), fill: if enabled { t.fill_accent } else { t.text_off } });
            let options = options.clone();
            for (i, o) in options.iter().enumerate() {
                let c = (1.0 - (sx - i as f32).abs()).clamp(0.0, 1.0);
                let col = fg.mix(t.on_fill_accent, c);
                let l = ui.text.layout(o, if c > 0.5 { t.body_strong } else { t.body }, sw);
                centered(out, &l, Rect::new(r.x + 3.0 + i as f32 * sw, r.y, sw, r.h), col);
            }
        }
        Kind::KeyBox { keys, listening } => {
            let hv = if ui.comp_hover_k(id).is_some() { 0.0 } else { n.hover.get() };
            let rad = if t.pills { r.h / 2.0 } else { t.r_small };
            if !t.outlined {
                out.push(Cmd::Rect { r, radius: rad, fill: t.control });
            }
            if hv > 0.001 {
                out.push(Cmd::Rect { r, radius: rad, fill: t.hover.alpha(0.7 * hv) });
            }
            if *listening {
                out.push(Cmd::Stroke { r, radius: rad, color: t.fill_accent, width: 2.0 });
            } else {
                out.push(Cmd::Stroke { r, radius: rad, color: t.control_edge, width: 1.0 });
            }
            let (s, col) = if *listening {
                (fvlang::t("key.press").to_string(), t.text2)
            } else if keys.is_empty() {
                ("+".to_string(), t.text2)
            } else {
                (keys.clone(), fg)
            };
            let px = if t.pills { 16.0 } else { 12.0 };
            let l = ui.text.layout(&s, t.body, (r.w - 2.0 * px).max(0.0));
            text(out, &l, r.x + px, (r.y + (r.h - l.h) / 2.0).round(), col);
        }
        Kind::Progress { value, shown, segments } => {
            let rad = r.h / 2.0;
            let segs = *segments;
            // (the position line along the window's bottom edge, not a bar in a message)
            if t.no_shade && r.b() >= ui.h - 1.0 {
                under_line(out, r, rad, 1.0);
            }
            if segs > 1 && segs <= 120 {
                let gap = 3.0;
                let w = (r.w - gap * (segs - 1) as f32) / segs as f32;
                let cur = value.unwrap_or(0.0).round() as i64;
                for i in 0..segs {
                    let x = r.x + i as f32 * (w + gap);
                    out.push(Cmd::Rect { r: Rect::new(x, r.y, w, r.h), radius: rad.min(w / 2.0), fill: if i as i64 == cur { t.fill_accent } else { t.track } });
                }
            } else {
                out.push(Cmd::Rect { r, radius: rad, fill: t.track });
                // A-B loop on the edge line: the part between A and B a little brighter, A and B marked
                if let Some((_, a, b)) = ui.ab_band.as_ref().filter(|(ids, ..)| ids.contains(&id)) {
                    let xa = r.x + r.w * a.clamp(0.0, 1.0);
                    if let Some(b) = b {
                        let xb = r.x + r.w * b.clamp(0.0, 1.0);
                        out.push(Cmd::Rect { r: Rect::new(xa, r.y, (xb - xa).max(2.0), r.h), radius: rad, fill: t.loop_fill });
                        out.push(Cmd::Rect { r: Rect::new((xb - 1.0).round(), r.y - 2.0, 2.0, r.h + 2.0), radius: 0.0, fill: t.loop_edge });
                    }
                    out.push(Cmd::Rect { r: Rect::new((xa - 1.0).round(), r.y - 2.0, 2.0, r.h + 2.0), radius: 0.0, fill: t.loop_edge });
                }
                match value {
                    Some(_) if segs > 120 => {
                        let f = (shown.get() / (segs - 1) as f32).clamp(0.0, 1.0);
                        let x = r.x + (r.w - 6.0) * f;
                        out.push(Cmd::Rect { r: Rect::new(x, r.y, 6.0, r.h), radius: rad, fill: t.accent_fg });
                    }
                    Some(_) => {
                        let f = shown.get().clamp(0.0, 1.0);
                        if f > 0.0 {
                            out.push(Cmd::Rect { r: Rect::new(r.x, r.y, (r.w * f).max(r.h), r.h), radius: rad, fill: t.accent_fg });
                        }
                    }
                    None => {
                        // busy: a piece 30% wide runs across every 1.6 s (the only drawing while saving)
                        let p = ((crate::anim::now() % 1.6) / 1.6) as f32;
                        let w = r.w * 0.3;
                        let x = r.x - w + p * (r.w + w);
                        out.push(Cmd::Clip(r));
                        out.push(Cmd::Rect { r: Rect::new(x, r.y, w, r.h), radius: rad, fill: t.accent_fg });
                        out.push(Cmd::Unclip);
                        crate::anim::mark_active();
                    }
                }
            }
        }
        Kind::Toast { text: s, icon } => {
            if clear_on(t) {
                clear_card(out, t, r, t.r_card, ui.glass, (crate::looks::own::MENU, t.flyout), (crate::looks::own::MENU_EDGE, t.flyout_edge));
            } else {
                out.push(Cmd::Shadow { r, radius: t.r_card, size: 20.0, color: t.shadow });
                out.push(Cmd::Rect { r, radius: t.r_card, fill: t.flyout });
                out.push(Cmd::Stroke { r, radius: t.r_card, color: t.flyout_edge, width: 1.0 });
            }
            let il = ui.text.layout(&icon.to_string(), t.icon, f32::INFINITY);
            // accent_fg: a hidden accent (a black accent) would hide the icon
            text(out, &il, r.x + 16.0, (r.y + (r.h - il.h) / 2.0).round(), t.accent_fg);
            // a message longer than its room takes a second line (it never loses its end)
            let mut st = t.body;
            st.wrap = true;
            let l = ui.text.layout(s, st, (r.w - 60.0).max(0.0));
            text(out, &l, r.x + 44.0, (r.y + (r.h - l.h) / 2.0).round(), t.text);
        }
        Kind::Tooltip { text: s } => {
            if clear_on(t) {
                clear_card(out, t, r, t.r_small, ui.glass, (crate::looks::own::TIP, t.tip), (crate::looks::own::TIP_EDGE, t.tip_edge));
            } else {
                out.push(Cmd::Shadow { r, radius: t.r_small, size: 10.0, color: t.shadow.alpha(0.7) });
                out.push(Cmd::Rect { r, radius: t.r_small, fill: t.tip });
                out.push(Cmd::Stroke { r, radius: t.r_small, color: t.tip_edge, width: 1.0 });
            }
            let mut st = t.caption;
            st.wrap = true;
            let l = ui.text.layout(s, st, 320.0);
            text(out, &l, r.x + 8.0, r.y + 6.0, t.text);
        }
        Kind::Peek { img } => {
            out.push(Cmd::Shadow { r, radius: t.r_small, size: 14.0, color: t.shadow.alpha(0.8) });
            out.push(Cmd::Thumb { id: *img, dst: r, radius: t.r_small, cover: true, opacity: 1.0 });
            out.push(Cmd::Stroke { r, radius: t.r_small, color: t.tip_edge, width: 1.0 });
        }
        Kind::Image { id: img, w, h, opacity, zoom, px, py, rot, max_fit } => {
            // only the file's own picture says where the video goes and what the glass shows (not a filmstrip tile,
            // a card's thumbnail)
            // (a song's cover card is the song's picture: its glass as before)
            let is_stage = ui.stage.map(|s| s == id).unwrap_or(true) || ui.cover_img == Some(id) || crate::util::flag("--any-image-place");
            if *w > 0.0 && *h > 0.0 {
                let (s, ang) = image_scale(r, *w, *h, rot.get(), *max_fit);
                let s = s * zoom.get();
                let (dw, dh) = (w * s, h * s);
                let (cx, cy) = (r.cx() + px.get(), r.cy() + py.get());
                let dst = Rect::new(cx - dw / 2.0, cy - dh / 2.0, dw, dh);
                // under a video the poster lies on the video's own whole pixels (`snap_like_video`); photos keep their
                // soft, exact edges
                let (dst, cx, cy) = if is_stage && ui.video_live.is_some() && !crate::util::flag("--poster-unsnapped") {
                    let d = crate::player::snap_like_video(dst, ang, rot.target(), r.intersect(&Rect::new(0.0, 0.0, ui.w, ui.h)), ui.scale);
                    (d, d.cx(), d.cy())
                } else {
                    (dst, cx, cy)
                };
                let o = opacity.get();
                // the user (30 Nov 2026): a small picture just enlarged to fit the window is smooth; once zoomed in
                // a lot its pixels are hard squares. The same for photos and GIFs. "A lot" = zoomed in past the fit
                // and every picture pixel at least 4 screen pixels wide. (`*w` is the real size; the bitmap may be a
                // smaller decode, which is reloaded in full past the screen size)
                let sharp = zoom.get() > 1.01 && s * ui.scale >= 4.0;
                if is_stage {
                    ui.image_place = Some((dst, ang, rot.target(), r));
                }
                if ang.abs() > 0.01 {
                    let (sn, cs) = ang.to_radians().sin_cos();
                    // rotate around the picture's centre
                    out.push(Cmd::Transform([cs, sn, -sn, cs, cx - cs * cx + sn * cy, cy - sn * cx - cs * cy]));
                    out.push(Cmd::Image { id: *img, dst, opacity: o, sharp });
                    out.push(Cmd::Untransform);
                } else {
                    out.push(Cmd::Image { id: *img, dst, opacity: o, sharp });
                    // over a playing video whose picture is on screen the compositor blurs the video itself, live
                    // (gfx `VIDEO_GLASS`); until its first picture, the poster's blurred copy
                    if is_stage {
                        let live = crate::gfx::LIVE_GLASS.load(std::sync::atomic::Ordering::Relaxed) && ui.video_live.as_ref().map(|v| v.is_shown()).unwrap_or(false);
                        ui.glass_live = live;
                        ui.glass_still = ui.glass_override.unwrap_or(*img);
                        ui.glass = Some((if live { crate::gfx::VIDEO_GLASS } else { ui.glass_still }, dst));
                    }
                }
                if is_stage {
                    ui.preview = Some((*img, *w, *h));
                }
            } else if is_stage {
                ui.glass = None; // no picture: glass falls back to its plain tint
                ui.image_place = None;
            }
        }
        Kind::Swatch { color, on } => {
            let hv = n.hover.get();
            let rad = (r.h / 2.0).min(t.r_small.max(6.0));
            if color.a < 0.999 {
                checker(out, r, rad);
            }
            out.push(Cmd::Rect { r, radius: rad, fill: *color });
            // two hairlines, one in the text colour outside and one against it inside: one of them shows whatever
            // the swatch's colour and the page's are (a black swatch on a dark page had only a 25% line)
            let against = if t.dark { Color::grey(0.0, 0.45) } else { Color::grey(1.0, 0.6) };
            out.push(Cmd::Stroke { r: r.inset(1.0), radius: (rad - 1.0).max(0.0), color: against, width: 1.0 });
            out.push(Cmd::Stroke { r, radius: rad, color: t.text.alpha(0.5 + 0.35 * hv), width: 1.0 });
            if *on {
                out.push(Cmd::Stroke { r: r.inset(-3.0), radius: rad + 3.0, color: t.text, width: 2.0 });
            }
        }
        Kind::ColorPad { mode, h, s, v, a } => {
            let (h, s, v, a) = (*h, *s, *v, *a);
            match mode {
                0 => {
                    // shade square: saturation across, brightness down (strips, each a gradient to black)
                    let n = 48;
                    let w = r.w / n as f32;
                    for i in 0..n {
                        let top = hsv(h, i as f32 / (n - 1) as f32, 1.0);
                        let mid = Color::rgba(top.r * 0.5, top.g * 0.5, top.b * 0.5, 1.0);
                        let sr = Rect::new(r.x + i as f32 * w, r.y, w + 0.6, r.h);
                        out.push(Cmd::VGradient { r: sr, stops: [(0.0, top), (0.5, mid), (1.0, Color::grey(0.0, 1.0))] });
                    }
                    out.push(Cmd::Stroke { r, radius: 0.0, color: t.text.alpha(0.2), width: 1.0 });
                    let (mx, my) = (r.x + s * r.w, r.y + (1.0 - v) * r.h);
                    out.push(Cmd::Stroke { r: Rect::new(mx - 7.0, my - 7.0, 14.0, 14.0), radius: 7.0, color: Color::grey(0.0, 0.6), width: 3.0 });
                    out.push(Cmd::Stroke { r: Rect::new(mx - 7.0, my - 7.0, 14.0, 14.0), radius: 7.0, color: Color::grey(1.0, 1.0), width: 1.5 });
                }
                _ => {
                    let rad = r.h / 2.0;
                    out.push(Cmd::ClipRound { r, radius: rad });
                    let n = 60;
                    let w = r.w / n as f32;
                    if *mode == 2 {
                        checker(out, r, 0.0);
                    }
                    let base = hsv(h, s, v);
                    for i in 0..n {
                        let f = i as f32 / (n - 1) as f32;
                        let c = if *mode == 1 { hsv(f, 1.0, 1.0) } else { base.alpha(f) };
                        out.push(Cmd::Rect { r: Rect::new(r.x + i as f32 * w, r.y, w + 0.6, r.h), radius: 0.0, fill: c });
                    }
                    out.push(Cmd::Unopacity);
                    out.push(Cmd::Stroke { r, radius: rad, color: t.text.alpha(0.2), width: 1.0 });
                    let f = if *mode == 1 { h } else { a };
                    let mx = r.x + rad + f * (r.w - 2.0 * rad);
                    let kr = Rect::new(mx - rad - 1.0, r.y - 1.0, 2.0 * rad + 2.0, r.h + 2.0);
                    out.push(Cmd::Stroke { r: kr, radius: rad + 1.0, color: Color::grey(0.0, 0.6), width: 3.0 });
                    out.push(Cmd::Stroke { r: kr, radius: rad + 1.0, color: Color::grey(1.0, 1.0), width: 1.5 });
                }
            }
        }
        Kind::LookCard { theme, title, sub, on } => {
            let hv = n.hover.get();
            let pr = n.press.get();
            let tt = (**theme).clone();
            let (title, sub, on) = (title.clone(), sub.clone(), *on);
            let pic = Rect::new(r.x, r.y, r.w, (r.w * 0.614).round());
            let rad = if t.r_card > 0.0 { (t.r_card * 0.8).clamp(6.0, 16.0) } else { 0.0 };
            let t = ui.theme.clone();
            let t = &t;
            look_card(ui, out, &tt, pic, rad);
            // the look in use: Halo a white ring with a soft glow; Ink an outline 3 px out; others the accent ring
            if on {
                if t.glows {
                    out.push(Cmd::Glow { r: pic, radius: rad, size: 22.0, color: Color::grey(1.0, 0.35 * t.glow.max(0.5)) });
                }
                let gap = if t.select_inverse { 3.0 } else { 0.0 };
                let ring = pic.inset(-1.0 - gap);
                out.push(Cmd::Stroke { r: ring, radius: rad + 1.0 + gap, color: if t.glows || t.select_inverse { t.text } else { t.accent_fg }, width: 2.0 });
            } else if hv > 0.01 || pr > 0.01 {
                out.push(Cmd::Stroke { r: pic.inset(-1.0), radius: rad + 1.0, color: t.text.alpha(0.35 * hv.max(pr)), width: 2.0 });
            }
            let l = ui.text.layout(&title, if on { t.body_strong } else { t.body }, r.w);
            text(out, &l, (r.x + (r.w - l.w) / 2.0).round(), pic.b() + 8.0, t.text);
            if !sub.is_empty() {
                let mut st = t.caption;
                st.size = 11.0;
                let l2 = ui.text.layout(&sub, st, r.w);
                text(out, &l2, (r.x + (r.w - l2.w) / 2.0).round(), pic.b() + 8.0 + l.h, text2(t));
            }
        }
        Kind::Grid(_) => {
            crate::grid::paint(ui, id, out);
            scroll_bar(ui, id, out);
        }
        Kind::Subs { text: s, en, size, marks } if r.w > 0.0 && r.h > 0.0 => {
            // 1.x: white on #C0000000 in every look, the look's corner radius
            out.push(Cmd::Rect { r, radius: t.r_small.min(r.h / 2.0), fill: Color::rgba(0.0, 0.0, 0.0, 0.753) });
            for (english, x, y, l) in crate::ui::subs_lay(&mut ui.text, t, s, en, *size, r) {
                if let Some((_, a, n)) = marks.hot.filter(|m| m.0 == english) {
                    // the word pointed at: a soft light box around it (1.34: white 22%, 4 round)
                    let pad = (l.size * 0.14).max(3.0);
                    for (rx, ry, rw, rh) in crate::text::TextSys::range_rects(&l.layout.0, a, n) {
                        out.push(Cmd::Rect { r: Rect::new((x + rx - pad).round(), (y + ry).round(), (rw + 2.0 * pad).round(), rh.round()), radius: 4.0, fill: Color::grey(1.0, 0.22) });
                    }
                }
                for &(_, a, n) in marks.saved.iter().filter(|m| m.0 == english) {
                    // a saved word: a light line under it
                    for (rx, ry, rw, rh) in crate::text::TextSys::range_rects(&l.layout.0, a, n) {
                        let ly = (y + ry + (rh + l.size) / 2.0 - l.size * 0.09).round() + 0.75;
                        out.push(Cmd::Line { x0: x + rx, y0: ly, x1: x + rx + rw, y1: ly, color: Color::grey(1.0, 0.52), width: 1.5 });
                    }
                }
                text(out, &l, x, y, if english { Color::grey(0.902, 1.0) } else { Color::grey(1.0, 1.0) });
            }
        }
        Kind::Rich(rich) => {
            let (hv, pr) = (n.hover.get(), n.press.get());
            if rich.press && hv > 0.001 {
                out.push(Cmd::Rect { r, radius: t.r_small, fill: t.hover.alpha(t.hover.a * hv * (1.0 - 0.45 * pr)) });
            }
            if rich.bar {
                out.push(Cmd::Rect { r: Rect::new(r.x + (rich.pad[0] - 8.0).max(0.0), r.y + 2.0, 2.0, r.h - 4.0), radius: 1.0, fill: t.accent_fg.alpha(1.0) });
            }
            let (lines, _, _) = crate::ui::rich_lay(&mut ui.text, t, rich, r.w);
            for ((x, y, l, num), p) in lines.into_iter().zip(&rich.paras) {
                let (x, y) = (r.x + x, (r.y + y).round());
                if let Some(nl) = num {
                    text(out, &nl, x - crate::ui::NUM_W, y, text2(t));
                }
                rich_text(out, &l, x, y, fg, text2(t), if p.size > 0.0 { p.size } else { t.body.size }, &p.runs);
            }
        }
        Kind::Subs { .. } | Kind::Spacer => {}
    }
}

/// A checkerboard behind see-through colours.
fn checker(out: &mut Vec<Cmd>, r: Rect, radius: f32) {
    out.push(Cmd::ClipRound { r, radius });
    out.push(Cmd::Rect { r, radius: 0.0, fill: Color::grey(0.85, 1.0) });
    let q = 5.0;
    let (nx, ny) = ((r.w / q).ceil() as i32, (r.h / q).ceil() as i32);
    for j in 0..ny {
        for i in 0..nx {
            if (i + j) % 2 == 0 {
                out.push(Cmd::Rect { r: Rect::new(r.x + i as f32 * q, r.y + j as f32 * q, q, q), radius: 0.0, fill: Color::grey(0.6, 1.0) });
            }
        }
    }
    out.push(Cmd::Unopacity);
}

/// HSV (0..1 each) to a colour.
pub fn hsv(h: f32, s: f32, v: f32) -> Color {
    let h = (h.fract() + 1.0).fract() * 6.0;
    let i = h.floor();
    let f = h - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    let (r, g, b) = match i as i32 {
        0 => (v, t, p),
        1 => (q, v, p),
        2 => (p, v, t),
        3 => (p, q, v),
        4 => (t, p, v),
        _ => (v, p, q),
    };
    Color::rgba(r, g, b, 1.0)
}

/// A colour as HSV (0..1 each).
pub fn to_hsv(c: Color) -> (f32, f32, f32) {
    let (mx, mn) = (c.r.max(c.g).max(c.b), c.r.min(c.g).min(c.b));
    let d = mx - mn;
    let h = if d <= 1e-6 {
        0.0
    } else if mx == c.r {
        ((c.g - c.b) / d).rem_euclid(6.0) / 6.0
    } else if mx == c.g {
        ((c.b - c.r) / d + 2.0) / 6.0
    } else {
        ((c.r - c.g) / d + 4.0) / 6.0
    };
    (h, if mx > 0.0 { d / mx } else { 0.0 }, mx)
}

/// A look in miniature over the current picture: the window colour, the picture fitted like in the viewer, then the
/// look's bars as small shapes in its own colours (`k` = card width / a 1000 DIP window).
fn look_card(ui: &mut Ui, out: &mut Vec<Cmd>, tt: &crate::theme::Theme, r: Rect, rad: f32) {
    use crate::theme::Layout;
    let k = r.w / 1000.0;
    out.push(Cmd::ClipRound { r, radius: rad });
    // a see-through window shows the desktop: a neutral stand-in
    if tt.window.a < 0.999 {
        out.push(Cmd::VGradient { r, stops: [(0.0, Color::hex(0x3A4A68)), (0.5, Color::hex(0x6A5A7A)), (1.0, Color::hex(0x8A6A5A))] });
    }
    out.push(Cmd::Rect { r, radius: 0.0, fill: tt.window });
    match ui.preview {
        Some((img, iw, ih)) if iw > 0.0 && ih > 0.0 => {
            let s = (r.w / iw).min(r.h / ih);
            let (dw, dh) = (iw * s, ih * s);
            out.push(Cmd::Image { id: img, dst: Rect::new(r.cx() - dw / 2.0, r.cy() - dh / 2.0, dw, dh), opacity: 1.0, sharp: false });
        }
        _ => out.push(Cmd::VGradient { r, stops: [(0.0, Color::hex(0x2B3A4F)), (0.55, Color::hex(0x7A6A55)), (1.0, Color::hex(0xC49A5A))] }),
    }
    let dot = |out: &mut Vec<Cmd>, cx: f32, cy: f32, c: Color| out.push(Cmd::Rect { r: Rect::new((cx - 2.5).round(), (cy - 2.5).round(), 5.0, 5.0), radius: 1.5, fill: c });
    let row = |out: &mut Vec<Cmd>, x0: f32, cy: f32, n: usize, step: f32, c: Color| {
        for i in 0..n {
            dot(out, x0 + i as f32 * step, cy, c);
        }
    };
    let glass = |out: &mut Vec<Cmd>, q: Rect, rr: f32, fill: Color, edge: Color| {
        if let (Some((img, dst)), crate::theme::Glass::Frosted) = (ui.glass, tt.glass) {
            let _ = dst;
            let _ = img;
        }
        out.push(Cmd::Rect { r: q, radius: rr, fill });
        if tt.highlight.a > 0.0 {
            out.push(Cmd::TopLight { r: q, radius: rr, color: tt.highlight, fade: rr.clamp(3.0, 8.0) });
        }
        if edge.a > 0.0 {
            out.push(Cmd::Stroke { r: q, radius: rr, color: edge, width: 1.0 });
        }
    };
    // glass bars look frosted: their tint a little more solid than over the real blur
    let frost = |c: Color| if tt.glass == crate::theme::Glass::Frosted { c.alpha(1.35).mix(Color::grey(if tt.dark { 0.25 } else { 0.95 }, c.a.min(1.0)), 0.25) } else { c };
    // (the bars in a colour of their own as they are: over clear glass nothing is mixed in)
    let bar = |top: bool| tt.bar_own(top).unwrap_or_else(|| frost(tt.bar_fill));
    let fg = tt.control_text;
    let ink = |top: bool, a: f32| { let c = tt.bar_own(top).unwrap_or(Color::grey(0.0, 1.0)); c.alpha(c.a * a) };
    let sw = 13.0_f32.max(r.w * 0.09);
    match tt.layout {
        Layout::Classic => {
            let th = (48.0 * k).max(13.0);
            let top = Rect::new(r.x, r.y, r.w, th);
            if tt.photo_bar_full && tt.bars_float {
                out.push(Cmd::VGradient { r: Rect::new(r.x, r.y, r.w, th * 1.4), stops: [(0.0, tt.top_bar), (0.5, tt.top_bar.alpha(0.6)), (1.0, tt.top_bar.alpha(0.0))] });
            } else if tt.photo_bar_full {
                out.push(Cmd::Rect { r: top, radius: 0.0, fill: tt.top_bar });
            } else {
                out.push(Cmd::Rect { r: top, radius: 0.0, fill: bar(true) });
            }
            row(out, r.x + 8.0, top.cy(), 4, 9.0, fg);
            row(out, r.r() - 26.0, top.cy(), 3, 9.0, fg);
            if tt.photo_bar_full {
                let b = Rect::new(r.x, r.b() - th, r.w, th);
                if tt.bars_float {
                    out.push(Cmd::VGradient { r: Rect::new(r.x, r.b() - th * 1.4, r.w, th * 1.4), stops: [(0.0, tt.bottom_bar.alpha(0.0)), (0.5, tt.bottom_bar.alpha(0.6)), (1.0, tt.bottom_bar)] });
                } else {
                    out.push(Cmd::Rect { r: b, radius: 0.0, fill: tt.bottom_bar });
                }
                row(out, r.x + 8.0, b.cy(), 3, 9.0, fg);
                dot(out, r.cx(), b.cy(), fg);
                row(out, r.r() - 35.0, b.cy(), 4, 9.0, fg);
                // the floating video bar above it
                let vb = Rect::new(r.cx() - r.w * 0.3, b.y - th * 0.95, r.w * 0.6, th * 0.8);
                glass(out, vb, (tt.r_float * k * 2.0).min(vb.h / 2.0), tt.bar_own(false).unwrap_or(tt.bar_fill), tt.surface_edge);
                dot(out, vb.x + 8.0, vb.cy(), fg);
                out.push(Cmd::Rect { r: Rect::new(vb.x + 16.0, vb.cy() - 1.0, vb.w - 32.0, 2.0), radius: 1.0, fill: tt.track });
                out.push(Cmd::Rect { r: Rect::new(vb.x + 16.0, vb.cy() - 1.0, (vb.w - 32.0) * 0.35, 2.0), radius: 1.0, fill: tt.accent });
                dot(out, vb.r() - 8.0, vb.cy(), fg);
            } else {
                let pb = Rect::new(r.cx() - r.w * 0.28, r.b() - 10.0 - th, r.w * 0.56, th);
                glass(out, pb, th / 2.0, bar(false), tt.surface_edge);
                row(out, pb.x + 10.0, pb.cy(), 6, (pb.w - 20.0) / 5.0, fg);
            }
            // side arrows
            for right in [false, true] {
                let q = Rect::new(if right { r.r() - 9.0 } else { r.x + 3.0 }, r.cy() - 8.0, 6.0, 16.0);
                out.push(Cmd::Rect { r: q, radius: 2.0, fill: tt.arrow });
            }
        }
        Layout::Islands => {
            let ph = (44.0 * k).max(12.0);
            let rr = ph / 2.0;
            let y = r.y + 5.0;
            let f = Rect::new(r.x + 5.0, y, r.w * 0.26, ph);
            let w = Rect::new(r.r() - 5.0 - r.w * 0.24, y, r.w * 0.24, ph);
            let nm = Rect::new(r.cx() - r.w * 0.12, y + 1.5, r.w * 0.24, ph - 3.0);
            for q in [f, nm, w] {
                glass(out, q, rr, bar(true), tt.surface_edge);
            }
            row(out, f.x + 7.0, f.cy(), 4, (f.w - 14.0) / 3.0, fg);
            row(out, w.x + 7.0, w.cy(), 3, (w.w - 14.0) / 2.0, fg);
            out.push(Cmd::Rect { r: Rect::new(nm.x + 8.0, nm.cy() - 1.5, nm.w - 16.0, 3.0), radius: 1.5, fill: tt.text.alpha(0.8) });
            // the capsule with the main button
            let ch = (86.0 * k).max(24.0);
            let cap = Rect::new(r.cx() - r.w * 0.32, r.b() - 5.0 - ch, r.w * 0.64, ch);
            glass(out, cap, ch * 0.4, bar(false), tt.surface_edge);
            out.push(Cmd::Rect { r: Rect::new(cap.x + 10.0, cap.y + ch * 0.28, cap.w - 20.0, 2.0), radius: 1.0, fill: tt.track });
            out.push(Cmd::Rect { r: Rect::new(cap.x + 10.0, cap.y + ch * 0.28, (cap.w - 20.0) * 0.4, 2.0), radius: 1.0, fill: tt.accent });
            let (cx, cy, d) = (cap.cx(), cap.y + ch * 0.66, ch * 0.5);
            match tt.main_btn {
                crate::theme::MainBtn::Halo => {
                    let g = tt.glow;
                    out.push(Cmd::Radial { cx, cy, r: d * 1.6, oy: 0.0, stops: [(0.3, Color::grey(1.0, 0.38 * g)), (0.55, Color::grey(1.0, 0.13 * g)), (1.0, Color::grey(1.0, 0.0))] });
                    out.push(Cmd::Ellipse { cx, cy, rx: d / 2.0 + 2.0, ry: d / 2.0 + 2.0, fill: Color::grey(0.0, 0.38) });
                    out.push(Cmd::Radial { cx, cy, r: d / 2.0, oy: 0.4, stops: [(0.0, Color::hex(0xFFFFFF)), (0.7, Color::hex(0xD6D6D6)), (1.0, Color::hex(0xC4C4C4))] });
                }
                _ => {
                    out.push(Cmd::Ellipse { cx, cy, rx: d / 2.0, ry: d / 2.0, fill: if tt.dark { Color::grey(1.0, 0.35) } else { Color::grey(1.0, 0.85) } });
                    out.push(Cmd::Stroke { r: Rect::new(cx - d / 2.0, cy - d / 2.0, d, d), radius: d / 2.0, color: tt.center_edge, width: 1.0 });
                }
            }
            dot(out, cx - d, cy, fg);
            dot(out, cx + d, cy, fg);
            dot(out, cap.x + 12.0, cy, fg);
            dot(out, cap.r() - 12.0, cy, fg);
        }
        Layout::Ink => {
            out.push(Cmd::VGradient { r: Rect::new(r.x, r.y, r.w, r.h * 0.3), stops: [(0.0, ink(true, 0.74)), (0.55, ink(true, 0.35)), (1.0, ink(true, 0.0))] });
            out.push(Cmd::VGradient { r: Rect::new(r.x, r.b() - r.h * 0.45, r.w, r.h * 0.45), stops: [(0.0, ink(false, 0.0)), (0.5, ink(false, 0.32)), (1.0, ink(false, 0.78))] });
            out.push(Cmd::Rect { r: Rect::new(r.x + 7.0, r.y + 8.0, r.w * 0.18, 3.0), radius: 1.5, fill: tt.text });
            row(out, r.r() - 40.0, r.y + 9.5, 5, 8.0, fg);
            let mut st = tt.body;
            st.size = (60.0 * k * 2.0).clamp(14.0, 40.0);
            st.weight = 400;
            let d = (64.0 * k * 1.6).max(14.0);
            let cap = Rect::new(r.r() - 8.0 - r.w * 0.36, r.b() - 8.0 - d * 0.82, r.w * 0.36, d * 0.82);
            // Ink's big time at the bottom left: a whole time ("1:24"), made to fit before the main button (30 Nov
            // 2026: only a "1" stood there, which read as a stray digit)
            st.tnum = true;
            let room = (cap.x - 4.0 - d - 6.0) - (r.x + 7.0);
            let mut l = ui.text.layout("1:24", st, f32::INFINITY);
            if l.w > room && room > 8.0 {
                st.size = (st.size * room / l.w).max(9.0);
                l = ui.text.layout("1:24", st, f32::INFINITY);
            }
            if l.w <= room + 0.5 {
                text(out, &l, r.x + 7.0, r.b() - 6.0 - l.h, tt.text);
            }
            out.push(Cmd::Ellipse { cx: cap.x - 4.0 - d / 2.0, cy: cap.cy(), rx: d / 2.0, ry: d / 2.0, fill: tt.accent });
            out.push(Cmd::Rect { r: cap, radius: cap.h / 2.0, fill: bar(false) });
            out.push(Cmd::Stroke { r: cap, radius: cap.h / 2.0, color: tt.surface_edge, width: 1.0 });
            row(out, cap.x + 8.0, cap.cy(), 5, (cap.w - 16.0) / 4.0, fg);
            out.push(Cmd::Rect { r: Rect::new(r.x, r.b() - 2.0, r.w * 0.3, 2.0), radius: 0.0, fill: tt.accent });
        }
    }
    let _ = sw;
    out.push(Cmd::Unopacity);
}

/// Fit scale (DIPs per picture pixel) of a `w`x`h` picture turned `ang` degrees in `r`, and the angle. Between
/// quarter turns the fit glides from the upright fit to the turned one, so a turn never jumps in size.
pub fn image_scale(r: Rect, w: f32, h: f32, ang: f32, max_fit: f32) -> (f32, f32) {
    let s0 = (r.w / w).min(r.h / h);
    let s1 = (r.w / h).min(r.h / w);
    let k = ang.to_radians().sin().powi(2);
    let s = s0 + (s1 - s0) * k;
    (s.min(max_fit), ang)
}

/// A switch's off look per theme: (track fill, track outline, outline width, knob). Neutral = outline + grey knob;
/// Halo = white 16% track + white knob; Ink = 1.5 px #6A6A6A outline + #9A9A9A knob. On: accent track, on_accent knob.
pub fn switch_off_look(t: &crate::theme::Theme) -> (Color, Color, f32, Color) {
    (t.switch_track, t.switch_edge, t.switch_edge_w, t.switch_knob)
}

thread_local! {
    /// `--old-squish`: the 1a behaviour (a pressed switch squished its whole row, label included), for comparisons.
    static OLD_SQUISH: bool = crate::util::flag("--old-squish");
}

/// Clear Settings: how dark the veil is at the sides and behind the column of settings (alpha of black). Behind the
/// column, a pure white frame becomes sRGB 0.28 (luminance ~0.064): Halo's text (#F4F4F4) is ~12:1 there and its
/// secondary text (white 62% over that) ~4.7:1, i.e. AA for normal text even over snow; elsewhere the video is only
/// lightly dimmed.
pub const VEIL_SIDES: f32 = 0.45;
pub const VEIL_COLUMN: f32 = 0.72;

/// Clear glass menus, popups, panes and toasts (Halo + Clear): no frost, the picture or video shows through a black
/// shade of this strength. The lightest that keeps AA text over a pure white frame (the user found 66% too dark):
/// the card becomes sRGB ~0.42 (luminance ~0.144): text #F4F4F4 ~4.9:1, secondary text (`CLEAR_TEXT2`) ~4.6:1.
pub const CLEAR_SHADE: f32 = 0.58;
/// Secondary text with Clear glass: white 88% (62% over the frost; there is less behind it now).
pub const CLEAR_TEXT2: f32 = 0.88;

fn clear_on(t: &crate::theme::Theme) -> bool {
    t.glass == Glass::Clear
}

/// The dark (or, in a light look, white) layer of see-through Settings.
fn backdrop_veil(t: &crate::theme::Theme) -> Color {
    if t.dark { Color::grey(0.0, 1.0) } else { Color::grey(1.0, 1.0) }
}

/// See-through Settings' soft top light (Halo: white 16% at the top centre, ~70% x 45% of the window).
fn backdrop_light(out: &mut Vec<Cmd>, t: &crate::theme::Theme, r: Rect) {
    let a = t.backdrop_light;
    if a <= 0.0 {
        return;
    }
    let rad = (r.w * 0.35).max(r.h * 0.45);
    out.push(Cmd::Clip(r));
    out.push(Cmd::Radial { cx: r.cx(), cy: r.y, r: rad, oy: 0.0, stops: [(0.0, Color::grey(1.0, a)), (0.45, Color::grey(1.0, a * 0.44)), (1.0, Color::grey(1.0, 0.0))] });
    out.push(Cmd::Unclip);
}

/// Secondary text colour: brighter with Clear glass (see `CLEAR_TEXT2`).
/// An on switch's knob: the look's own, or the dark one on a light track where the accent hides (a black accent).
pub fn knob_on(t: &crate::theme::Theme) -> Color {
    if t.fill_accent != t.accent { t.on_fill_accent } else { t.on_accent }
}

fn text2(t: &crate::theme::Theme) -> Color {
    if clear_on(t) && !t.owns(crate::looks::own::TEXT2) { Color::grey(1.0, CLEAR_TEXT2) } else { t.text2 }
}

/// A clear glass card: the shade, the bars' brighter edge and the top light; no frost, no shadow (a shadow under a
/// see-through card would show inside it as a smudge).
/// (`fill` and `edge`: the bit of the part that colours it, and its colour: used once the look's owner set it, `Theme::own`)
fn clear_card(out: &mut Vec<Cmd>, t: &crate::theme::Theme, r: Rect, radius: f32, glass: Option<(u32, Rect)>, fill: (u32, Color), edge: (u32, Color)) {
    // the Glass slider: the blurred picture under the shade (the same shade at every point: readable, calm)
    if let Some((img, dst)) = glass.filter(|_| t.frost > 0.002) {
        out.push(Cmd::Glass { r, radius, image: img, image_dst: dst, tint: Color::grey(0.0, 0.0), frost: t.frost });
    }
    tinted(out, r, radius, CLEAR_SHADE, t.owns(fill.0).then_some(fill.1));
    if t.highlight.a > 0.0 {
        out.push(Cmd::TopLight { r, radius, color: t.highlight, fade: radius.clamp(8.0, 20.0) });
    }
    out.push(Cmd::Stroke { r, radius, color: if t.owns(edge.0) { edge.1 } else { Color::grey(1.0, 0.22) }, width: 1.0 });
}

/// Clear glass's shade, or a colour of its own over it: the more see-through that colour is, the more of the shade stays
/// (fully see-through = the plain glass, so text on it stays readable).
fn tinted(out: &mut Vec<Cmd>, r: Rect, radius: f32, shade: f32, c: Option<Color>) {
    let a = c.map(|c| c.a).unwrap_or(0.0);
    if a < 0.999 {
        out.push(Cmd::Rect { r, radius, fill: Color::grey(0.0, shade * (1.0 - a)) });
    }
    if let Some(c) = c.filter(|_| a > 0.001) {
        out.push(Cmd::Rect { r, radius, fill: c });
    }
}

/// The colour of its own that Settings and All files have (over their dark layer; its see-through part shows that).
fn page_own(t: &crate::theme::Theme) -> Option<Color> {
    t.owns(crate::looks::own::PAGE).then_some(t.page)
}

/// The chapters' gaps in the time bar's line from `x0` to `x1` (their middles; ones too close together to see are left out).
fn seek_parts(ui: &Ui, id: Id, x0: f32, x1: f32) -> Vec<f32> {
    let mut v: Vec<f32> = Vec::new();
    if ui.seek == Some(id) {
        for c in &ui.chapters {
            let x = (x0 + (x1 - x0) * c).round();
            if x - v.last().copied().unwrap_or(x0) >= 7.0 && x1 - x >= 7.0 {
                v.push(x);
            }
        }
    }
    v
}

/// The line from `x0` to `to`, with a gap of 2 at every chapter (the picture or the bar shows through: no colour of its
/// own, so it fits every look).
fn line_parts(out: &mut Vec<Cmd>, gaps: &[f32], x0: f32, to: f32, y: f32, h: f32, fill: Color) {
    let mut from = x0;
    for &g in gaps.iter().chain([&f32::INFINITY]) {
        let end = to.min(g - 1.0);
        if end > from || gaps.is_empty() {
            out.push(Cmd::Rect { r: Rect::new(from, y, end - from, h), radius: (h / 2.0).min((end - from).max(0.0) / 2.0), fill });
        }
        from = g + 1.0;
        if from >= to {
            break;
        }
    }
}

/// The soft dark line under Ink's position line while its shade is off.
fn under_line(out: &mut Vec<Cmd>, r: Rect, radius: f32, k: f32) {
    out.push(Cmd::Glow { r, radius, size: 8.0, color: Color::grey(0.0, 0.5 * k) });
    out.push(Cmd::Rect { r, radius, fill: Color::grey(0.0, 0.45 * k) });
}

/// The time bar along the window's bottom edge (Ink's position line, every mini player's line): at rest the thin line
/// it always was (`rest` thick, flush with the edge, 0 = unseen); as the pointer comes near (`g` = 0..1, the hover or
/// the press) it grows thicker, rises off the edge, gets a thumb, and the time ("1:23 / 4:56") shows above the thumb.
/// No box: the text carries the soft shadow of text over the picture (DIRECTION section 4). The user, 30 Nov 2026:
/// Ink had no way to seek with the mouse; neither had any mini player.
fn edge_seek(ui: &mut Ui, id: Id, r: Rect, f: f32, g: f32, enabled: bool, out: &mut Vec<Cmd>) {
    let Some((_, rest, label)) = ui.edge.clone() else { return };
    let laid = if label.is_empty() || g <= 0.01 {
        None
    } else {
        let mut st = role_style(&ui.theme, TextRole::OnPicture2);
        st.wrap = false;
        Some(ui.text.layout(&label, st, 400.0))
    };
    let hover = ui.seek_at.clone().filter(|_| g > 0.01).map(|(_, h)| {
        let mut st = role_style(&ui.theme, TextRole::OnPicture2);
        st.wrap = false;
        ui.text.layout(&h, st, 400.0)
    });
    let t = &ui.theme;
    let g = g.clamp(0.0, 1.0);
    let lerp = |a: f32, b: f32| a + (b - a) * g;
    let h = lerp(rest, 6.0);
    if rest <= 0.0 && g <= 0.0 {
        return;
    }
    let m = crate::ui::EDGE_END * g;
    let (x0, x1) = (r.x + m, r.r() - m);
    // the line's middle: on the edge at rest, 11 DIPs up when grown (the thumb fits inside the window)
    let cy = lerp(r.b() - rest / 2.0, r.b() - 11.0);
    let rad = h / 2.0;
    let line = Rect::new(x0, cy - h / 2.0, x1 - x0, h);
    let track = if rest <= 0.0 { t.track.alpha(t.track.a * g) } else { t.track };
    // (Ink without its shade: a white line on a white picture can't be seen, so it lies on a soft dark one)
    if t.no_shade {
        under_line(out, line, rad, if rest <= 0.0 { g } else { 1.0 });
    }
    let parts = seek_parts(ui, id, x0, x1);
    line_parts(out, &parts, x0, x1, line.y, h, track);
    if let Some((_, a, b)) = ui.ab_band.as_ref().filter(|(ids, ..)| ids.contains(&id)) {
        let xa = x0 + (x1 - x0) * a.clamp(0.0, 1.0);
        if let Some(b) = b {
            let xb = x0 + (x1 - x0) * b.clamp(0.0, 1.0);
            out.push(Cmd::Rect { r: Rect::new(xa, line.y, (xb - xa).max(2.0), h), radius: rad, fill: t.loop_fill });
            out.push(Cmd::Rect { r: Rect::new((xb - 1.0).round(), line.y - 2.0, 2.0, h + 4.0), radius: 0.0, fill: t.loop_edge });
        }
        out.push(Cmd::Rect { r: Rect::new((xa - 1.0).round(), line.y - 2.0, 2.0, h + 4.0), radius: 0.0, fill: t.loop_edge });
    }
    let tx = x0 + (x1 - x0) * f;
    let played = if enabled { t.accent_fg } else { t.text_off };
    let played = if rest <= 0.0 { played.alpha(played.a * g) } else { played };
    if tx > x0 {
        line_parts(out, &parts, x0, tx, line.y, h, played);
    }
    if g <= 0.01 {
        return;
    }
    // the thumb: a plain dot in the knob colour with a soft shadow, growing in
    let rin = 7.0 * g;
    out.push(Cmd::Shadow { r: Rect::new(tx - rin, cy - rin, 2.0 * rin, 2.0 * rin), radius: rin, size: 6.0, color: Color::grey(0.0, 0.3 * g) });
    out.push(Cmd::Ellipse { cx: tx, cy, rx: rin, ry: rin, fill: if enabled { t.thumb } else { t.text_off } });
    if t.thumb_edge.a > 0.0 {
        out.push(Cmd::Stroke { r: Rect::new(tx - rin, cy - rin, 2.0 * rin, 2.0 * rin), radius: rin, color: t.thumb_edge.alpha(t.thumb_edge.a * g), width: 1.0 });
    }
    // the time above the thumb (kept inside the window); where a click would land, above the pointer (that one alone
    // where the two would touch)
    let mut words = Vec::new();
    let place = |x: f32, w: f32| (x - w / 2.0).clamp(r.x + 6.0, (r.r() - 6.0 - w).max(r.x + 6.0)).round();
    if let Some(h) = hover {
        words.push((place(ui.mouse.0, h.w), h));
    }
    if let Some(l) = laid {
        let x = place(tx, l.w);
        if words.first().is_none_or(|(hx, h)| x > hx + h.w + 10.0 || hx > &(x + l.w + 10.0)) {
            words.push((x, l));
        }
    }
    for (x, l) in words {
        let y = (cy - rin - 6.0 - l.h).round();
        text(out, &l, x, y + 1.0, Color::grey(0.0, 0.45 * g));
        text(out, &l, x + 0.5, y + 1.5, Color::grey(0.0, 0.3 * g));
        text(out, &l, x, y, Color::grey(1.0, g));
    }
}
