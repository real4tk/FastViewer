// The UI layer: a retained tree of nodes, flexbox-like layout, hit-testing, mouse / keyboard / focus handling, the
// overlay (menus, toasts, tooltips) and frame building. Drawing of each kind of control is in paint.rs, text editing
// in textbox.rs, screen-reader output in a11y.rs.
//
// Surfaces: everything is drawn into the base (swap chain) except nodes that own a `Layer`; a layer and its subtree go
// into their own DirectComposition surface, which is drawn again only when something inside it changes. Moving or
// fading a layer never redraws it.
use crate::anim::{self, Anim, Curve};
use crate::util::ClampOk;
use crate::gfx::{Cmd, Done, Frame, HoverMsg, LayerMsg, Prop};
use crate::text::TextSys;
use crate::textbox::TextBox;
use crate::theme::Theme;
use crate::util::Color;
use crate::util::Rect;
use std::sync::Arc;

pub type Id = usize;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Size {
    Auto,
    Px(f32),
    Fill(f32),
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Dir {
    Row,
    Col,
    Stack,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Align {
    Start,
    Center,
    End,
    Stretch,
}

/// Placement inside the parent, outside the normal flow (overlays, floating bars).
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Abs {
    pub h: Align,
    pub v: Align,
    pub x: f32,
    pub y: f32,
    /// Right and bottom margins when stretched.
    pub x2: f32,
    pub y2: f32,
}

#[derive(Clone, Debug)]
pub struct Style {
    pub dir: Dir,
    pub w: Size,
    pub h: Size,
    pub pad: [f32; 4],
    pub gap: f32,
    pub align: Align,
    pub justify: Align,
    pub abs: Option<Abs>,
    pub max_w: f32,
}

impl Style {
    pub fn new(dir: Dir) -> Style {
        Style { dir, w: Size::Auto, h: Size::Auto, pad: [0.0; 4], gap: 0.0, align: Align::Center, justify: Align::Start, abs: None, max_w: f32::INFINITY }
    }
    pub fn row() -> Style {
        Style::new(Dir::Row)
    }
    pub fn col() -> Style {
        Style { align: Align::Stretch, ..Style::new(Dir::Col) }
    }
    pub fn stack() -> Style {
        Style { align: Align::Stretch, ..Style::new(Dir::Stack) }
    }
    pub fn leaf() -> Style {
        Style::new(Dir::Stack)
    }
    pub fn w(mut self, s: Size) -> Style {
        self.w = s;
        self
    }
    pub fn h(mut self, s: Size) -> Style {
        self.h = s;
        self
    }
    pub fn fill(self) -> Style {
        self.w(Size::Fill(1.0)).h(Size::Fill(1.0))
    }
    pub fn pad(mut self, l: f32, t: f32, r: f32, b: f32) -> Style {
        self.pad = [l, t, r, b];
        self
    }
    pub fn pad_all(self, p: f32) -> Style {
        self.pad(p, p, p, p)
    }
    pub fn gap(mut self, g: f32) -> Style {
        self.gap = g;
        self
    }
    pub fn align(mut self, a: Align) -> Style {
        self.align = a;
        self
    }
    pub fn justify(mut self, a: Align) -> Style {
        self.justify = a;
        self
    }
    pub fn abs(mut self, h: Align, v: Align, x: f32, y: f32) -> Style {
        self.abs = Some(Abs { h, v, x, y, x2: x, y2: y });
        self
    }
    /// Stretched with its own margin on each side.
    pub fn abs_edges(mut self, h: Align, v: Align, l: f32, t: f32, r: f32, b: f32) -> Style {
        self.abs = Some(Abs { h, v, x: l, y: t, x2: r, y2: b });
        self
    }
    pub fn max_w(mut self, w: f32) -> Style {
        self.max_w = w;
        self
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Fill {
    None,
    /// A song without a cover: a quiet square a step lighter (darker) than the window, in every look.
    Placeholder,
    Window,
    Surface,
    Flyout,
    /// A card to read over a moving picture (the word card): the pane's colour laid over the window colour, never less
    /// than 96% of it, in every look (clear glass too).
    Reading,
    /// A flyout that must never show what lies under it (the colour picker: the page's text ran through its sliders
    /// in a look with a black accent, audit item 15): the flyout colour laid over the window colour, opaque.
    FlyoutSolid,
    /// Frosted: the blurred picture behind, then the surface colour.
    Glass,
    /// The volume / speed popups: frosted like the bars; with Clear glass a shaded clear card like the menus.
    Pop,
    Control,
    /// The dark layer behind a dialog.
    Dim,
    /// A video dims slightly while the controls show (1.x's ScrimFill, 20 % black): only over the picture itself.
    Scrim,
    /// See-through Settings (DIRECTION.md §1.6, §5): the current picture (blurred in looks with blur, sharp otherwise)
    /// under a dark layer dark enough for 4.5:1 text over its brightest pixel (`Ui::backdrop_bright`).
    Backdrop,
    /// Clear Settings (Halo + Clear glass): no picture of its own; the live picture or video under it shows through,
    /// lightly dimmed at the sides and darker behind the column of settings (its children's area) for 4.5:1 text.
    Veil,
    /// The same veil over the whole page, evenly (the grid: its tiles fill the page, there is no column).
    VeilAll,
    /// A floating bar (true: at the top): glass in the bars' own colour when the look's owner gave them one (`Theme::own`).
    GlassBar(bool),
    /// The edit mode over the picture: a light veil under the bars, a frame around a bar (true = it can be dragged),
    /// the mark where a dragged button will land.
    EditVeil,
    EditFrame(bool),
    EditMark,
    /// The outline while a file is dragged over the window (phase 5).
    DropRing,
    /// The grid a dragged bar snaps to (edit mode; shown while dragging).
    EditGrid,
    /// A guide line of a snap (edit mode).
    EditGuide,
    /// Six dots: "take me here" (the edit mode's card).
    EditGrip,
    /// Ink's scrims (DIRECTION §4): black gradients over the top 150 / bottom 280 DIPs of the picture.
    ScrimTop,
    ScrimBottom,
    /// A hairline divider between groups of buttons (the look's Divider).
    Divider,
    /// The File info pane (PanelBg).
    Pane,
    /// Dialog cards (DialogBg).
    Dialog,
    /// Classic bars (true = top): TopBarBg / BottomBarBg, a fading shade when the look's bars float (Clean).
    Bar(bool),
    /// "Soft shade behind bars" (true = top): a faint fade behind see-through bars, darkest at the window's edge.
    Shade(bool),
    /// Side arrows (ArrowBg).
    Arrow,
    /// Settings rows (CardBg, CardEdge): Halo's glass cards, 1.x's Settings cards.
    Card,
    /// The trim bar's parts over its filmstrip (phase 4b): 0 the dim outside the part, 1 the part's frame,
    /// 2 a handle, 3 the play head, 4 the whole video's line under a zoomed strip, 5 the zoomed piece on it.
    Trim(u8),
    /// The crop frame's parts (phase 4b): 0 the dim outside, 1 the frame with its thirds, 2 a side grip (a white bar;
    /// round 6: also the corners' squares), 3-6 a corner's white bracket inside the frame (top-left, top-right,
    /// bottom-right, bottom-left; round 7).
    Crop(u8),
}

/// A Link button's label "text\u{1F}link" as drawn ("text  link") and where the link word starts (UTF-16).
pub fn link_text(label: &str) -> (String, Option<(u32, u32)>) {
    match label.split_once('\u{1F}') {
        Some((a, b)) => {
            let disp = format!("{a}\u{A0} {b}");
            let start = (a.encode_utf16().count() + 2) as u32;
            (disp, Some((start, b.encode_utf16().count() as u32)))
        }
        None => (label.to_string(), Some((0, label.encode_utf16().count() as u32))),
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum BtnLook {
    /// Transparent until pointed at (icon buttons on bars).
    Subtle,
    /// A quiet text link in the secondary colour, underlined when pointed at (Settings' "More" / "Less").
    Link,
    Standard,
    Accent,
    /// Window caption buttons (close turns red).
    Caption,
    CaptionClose,
    /// Halo's main button: white radial body, dark socket rings, soft white glow (sized from its box).
    Halo,
    /// Ink's main button: solid #F2F2F2 disc, dark edge and shadow, black glyph.
    Disc,
    /// Liquid Glass's main button: a round piece of brighter frosted glass with a rim.
    Orb,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum TextRole {
    Body,
    Strong,
    Caption,
    /// Caption size in the secondary colour (a video's length next to its time).
    Caption2,
    Subtitle,
    Title,
    Secondary,
    /// A small heading (Settings search groups): capitals in looks with capital menu headings, in the heading colour.
    Heading,
    /// The icon beside such a heading, and a big quiet icon (an empty state).
    HeadingIcon,
    BigIcon,
    /// Halo's leading icon on a Settings row.
    RowIcon,
    /// Text straight over the picture (Ink's top row: name 15/600, facts 13 text2), with a soft shadow.
    OnPicture,
    OnPicture2,
    /// Ink's corner counter: the number (60 or 28 px) and its "/ 48" part (22 or 15 px, text2), with a shadow.
    Display,
    DisplaySmall,
    Display2,
    Display2Small,
    /// A big number on a stats tile (Settings > About): the title's font, at most 26 px, figures of one width.
    Stat,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ItemKind {
    Item,
    Check(bool),
    Separator,
    Heading,
    /// A row that opens a side menu with these items (the right-click menu's File / View).
    Sub(Vec<MenuItem>),
    /// A row with small filled buttons at its right, each its own choice (1.x's "Make smoother  [2x] [4x]": two
    /// choices, no side menu). Enter or a click on the row picks the first; a click on a button, or the key of its
    /// first character ("2" / "4"), picks that one.
    Pair(Vec<(u32, String)>),
}

/// Where a `Pair` row's buttons are (left to right) in a row `row` of a menu with padding `pad`.
pub fn pair_rects(row: Rect, pad: f32, n: usize) -> Vec<Rect> {
    let (w, h, gap) = (44.0, 26.0, 6.0);
    let rr = row.r() - pad - 8.0;
    (0..n).map(|k| Rect::new(rr - (n - k) as f32 * w - (n - 1 - k) as f32 * gap, (row.y + (row.h - h) / 2.0).round(), w, h)).collect()
}

#[derive(Clone, Debug, PartialEq)]
pub struct MenuItem {
    pub id: u32,
    pub label: String,
    pub icon: Option<char>,
    pub key: String,
    pub kind: ItemKind,
    pub enabled: bool,
    /// Shown beside the row when the pointer rests on it, also on a greyed row (why it is greyed).
    pub tip: String,
    /// The menu stays open after it (a step that is pressed several times in a row).
    pub stay: bool,
}

impl MenuItem {
    pub fn item(id: u32, icon: Option<char>, label: &str, key: &str) -> MenuItem {
        MenuItem { id, label: label.into(), icon, key: key.into(), kind: ItemKind::Item, enabled: true, tip: String::new(), stay: false }
    }
    pub fn check(id: u32, label: &str, on: bool) -> MenuItem {
        MenuItem { id, label: label.into(), icon: None, key: String::new(), kind: ItemKind::Check(on), enabled: true, tip: String::new(), stay: false }
    }
    pub fn sep() -> MenuItem {
        MenuItem { id: 0, label: String::new(), icon: None, key: String::new(), kind: ItemKind::Separator, enabled: false, tip: String::new(), stay: false }
    }
    pub fn heading(label: &str) -> MenuItem {
        MenuItem { id: 0, label: label.into(), icon: None, key: String::new(), kind: ItemKind::Heading, enabled: false, tip: String::new(), stay: false }
    }
    /// A row that opens a side menu.
    pub fn sub(icon: Option<char>, label: &str, items: Vec<MenuItem>) -> MenuItem {
        MenuItem { id: 0, label: label.into(), icon, key: String::new(), kind: ItemKind::Sub(items), enabled: true, tip: String::new(), stay: false }
    }
    pub fn pair(icon: char, label: &str, choices: &[(u32, &str)]) -> MenuItem {
        let ch: Vec<(u32, String)> = choices.iter().map(|(i, l)| (*i, l.to_string())).collect();
        MenuItem { id: ch.first().map(|c| c.0).unwrap_or(0), label: label.into(), icon: Some(icon), key: String::new(), kind: ItemKind::Pair(ch), enabled: true, tip: String::new(), stay: false }
    }
    pub fn height(&self, item_h: f32) -> f32 {
        match self.kind {
            ItemKind::Separator => 9.0,
            ItemKind::Heading => 30.0,
            _ => item_h,
        }
    }
    pub fn with_icon(mut self, g: char) -> MenuItem {
        self.icon = Some(g);
        self
    }
}

/// Smooth scrolling shared by scroll views and lists: wheel notches merge into one glide.
#[derive(Clone, Debug)]
pub struct Scroller {
    pub offset: Anim,
    pub max: f32,
    pub bar: Anim,
    pub thumb_drag: Option<(f32, f32)>,
}
impl Scroller {
    pub fn new() -> Scroller {
        Scroller { offset: Anim::new(0.0), max: 0.0, bar: Anim::new(0.0), thumb_drag: None }
    }
    pub fn by(&mut self, d: f32, ms: f32) {
        let t = (self.offset.target() + d).clamp(0.0, self.max.max(0.0));
        self.offset.to(t, ms, Curve::Out3);
    }
    pub fn to(&mut self, v: f32, ms: f32) {
        self.offset.to(v.clamp(0.0, self.max.max(0.0)), ms, Curve::Out3);
    }
}

pub enum Kind {
    Panel { fill: Fill, radius: f32, edge: bool, shadow: bool },
    Label { text: String, role: TextRole, wrap: bool },
    Button { label: String, icon: Option<char>, look: BtnLook, toggle: Option<bool>, on: Anim },
    Slider { value: f32, min: f32, max: f32, step: f32, shown: Anim, drag: bool, thumb: Anim },
    Switch { on: bool, label: String, knob: Anim },
    TextBox(Box<TextBox>),
    Scroll(Scroller),
    /// A list, or (rail = true) the Settings side rail: rows with icons, the current one marked by a sliding fill.
    List { items: Vec<String>, icons: Vec<char>, row: f32, rail: bool, sel: Option<usize>, hot: Option<usize>, sel_y: Anim, hot_y: Anim, scroll: Scroller },
    /// `scroll`: a menu taller than the window scrolls (wheel, keys); hot_y is in unscrolled content coordinates.
    Menu { items: Vec<MenuItem>, hot: Option<usize>, hot_y: Anim, owner: Id, min_w: f32, scroll: Scroller },
    /// Shows the chosen option; opens a menu of the options (Ev::Select).
    Dropdown { options: Vec<String>, sel: usize },
    /// A few options side by side; the chosen one is a sliding pill (Ev::Select).
    Segmented { options: Vec<String>, sel: usize, sel_x: Anim },
    /// Click (or Enter), then press a key combination: it is shown and reported (Ev::Keys). Esc cancels, Backspace clears.
    KeyBox { keys: String, listening: bool },
    /// A thin progress line. `value` None = busy (a moving piece). `segments` > 1: one piece per file, `value` = index.
    Progress { value: Option<f32>, shown: Anim, segments: u32 },
    Toast { text: String, icon: char },
    Tooltip { text: String },
    /// A picture fitted into the node. `w`, `h` = its real upright size (pixels; the bitmap may be smaller); `zoom` x the
    /// fit size (1 = fit), `px`/`py` pan in DIPs from the centre, `rot` degrees clockwise (animated turns), `max_fit` caps
    /// the fit size (DIPs per picture pixel: "small photos at actual size").
    Image { id: u32, w: f32, h: f32, opacity: Anim, zoom: Anim, px: Anim, py: Anim, rot: Anim, max_fit: f32 },
    /// The small picture above the time bar.
    Peek { img: u32 },
    /// A colour sample you can click (the Custom look editor): its colour over a checkerboard when see-through.
    Swatch { color: Color, on: bool },
    /// A look shown live on the current picture (the look picker, the Custom look editor's preview): the look's own
    /// bars in miniature, drawn with that look's token set (its title and `sub` under it). `on` = the look in use.
    LookCard { theme: Box<crate::theme::Theme>, title: String, sub: String, on: bool },
    /// The colour picker's fields: mode 0 = shade square (s, v), 1 = hue bar, 2 = see-through bar (Ev::Pad).
    ColorPad { mode: u8, h: f32, s: f32, v: f32, a: f32 },
    /// The grid of thumbnails / the thumbnail strip (grid.rs): one control that lays out and draws only the tiles
    /// on screen. A click on a tile = Ev::Select(id, tile).
    Grid(Box<crate::grid::Grid>),
    /// Subtitles over the video (phase 4c, 1.x's look): `text` (the lines that are on) white on 75% black, its
    /// English under it (light grey, 0.88 size); `size` = the font size (DIPs). Either may be empty.
    Subs { text: String, en: String, size: f32, marks: SubMarks },
    /// Text of several weights, sizes and colours, in paragraphs (the word card, My words); a row to press when
    /// `press` (a click = Ev::Click, lit like a Subtle button).
    Rich(Box<Rich>),
    Spacer,
}

/// The words marked in the subtitles: (in the English line, UTF-16 start, length). Empty most of the time.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct SubMarks {
    /// The word under the pointer, or the one whose card is open.
    pub hot: Option<(bool, u32, u32)>,
    /// Saved words: a light line under them.
    pub saved: Vec<(bool, u32, u32)>,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Para {
    pub runs: Vec<crate::text::Run>,
    /// The font size (0 = the body's), the look's title font instead of its body font, room above it.
    pub size: f32,
    pub title: bool,
    pub gap: f32,
    /// At most this many lines (0 = all).
    pub lines: usize,
    /// A number in a column of its own, so a long text wraps under itself.
    pub num: String,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Rich {
    pub paras: Vec<Para>,
    pub press: bool,
    /// Left, top, right, bottom room inside.
    pub pad: [f32; 4],
    /// A thin accent line at its left (the meaning that fits the line).
    pub bar: bool,
}

/// The number column of a `Para`.
pub const NUM_W: f32 = 20.0;

impl Rich {
    pub fn words(&self) -> String {
        self.paras.iter().map(|p| (if p.num.is_empty() { String::new() } else { format!("{} ", p.num) }) + &p.runs.iter().map(|r| r.text.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n")
    }
}

/// A `Rich`'s laid-out paragraphs: (x, y inside the node, the text, its number), and the whole size, `aw` wide.
pub fn rich_lay(ts: &mut crate::text::TextSys, t: &Theme, r: &Rich, aw: f32) -> (Vec<(f32, f32, crate::text::Laid, Option<crate::text::Laid>)>, f32, f32) {
    let mut out = Vec::with_capacity(r.paras.len());
    let (mut y, mut w) = (r.pad[1], 0.0f32);
    for p in &r.paras {
        let mut st = if p.title { role_style(t, TextRole::Subtitle) } else { t.body };
        if p.size > 0.0 {
            st.size = p.size;
        }
        st.align = 0;
        let x = r.pad[0] + if p.num.is_empty() { 0.0 } else { NUM_W };
        y += p.gap;
        let l = ts.rich(&p.runs, st, (aw - x - r.pad[2]).max(20.0), p.lines);
        let n = (!p.num.is_empty()).then(|| ts.layout(&p.num, st, f32::INFINITY));
        let h = l.h.ceil();
        w = w.max(x + l.w.ceil() + r.pad[2]);
        out.push((x, y, l, n));
        y += h;
    }
    (out, w, y + r.pad[3])
}

/// Subtitles: the two text styles (original, English) and the box's padding (x, y) and the gap between them.
pub fn subs_styles(t: &Theme, size: f32) -> (crate::text::TextStyle, crate::text::TextStyle, f32, f32, f32) {
    let mut a = t.body;
    a.size = size.max(8.0);
    a.weight = 500;
    a.align = 1;
    a.wrap = true;
    a.ellipsis = false;
    a.tnum = false;
    a.spacing = 0.0;
    let mut b = a;
    b.size = a.size * 0.88;
    b.weight = 400;
    (a, b, (a.size * 0.42).round(), (a.size * 0.2).round(), (a.size * 0.12).round())
}

/// Subtitles: their two texts as drawn in the box `r`: (which: English?, x, y, the text).
pub fn subs_lay(ts: &mut crate::text::TextSys, t: &Theme, text: &str, en: &str, size: f32, r: Rect) -> Vec<(bool, f32, f32, crate::text::Laid)> {
    let (a, b, px, py, gap) = subs_styles(t, size);
    let inner = r.w - 2.0 * px;
    let mut y = r.y + py;
    let mut out = Vec::with_capacity(2);
    if !text.is_empty() {
        let l = ts.layout(text, a, inner + 0.5);
        let h = l.h.ceil();
        out.push((false, r.x + px, y, l));
        y += h + gap;
    }
    if !en.is_empty() {
        let l = ts.layout(en, b, inner + 0.5);
        out.push((true, r.x + px, y, l));
    }
    out
}

/// Subtitles: the box's size (DIPs) for at most `aw` wide.
pub fn subs_measure(ts: &mut crate::text::TextSys, t: &Theme, text: &str, en: &str, size: f32, aw: f32) -> (f32, f32) {
    let (mut a, mut b, px, py, gap) = subs_styles(t, size);
    // measured left-aligned: a centred layout reports the whole width it was given, the box hugs the text
    a.align = 0;
    b.align = 0;
    let inner = (aw - 2.0 * px).max(20.0);
    let mut w: f32 = 0.0;
    let mut h = 0.0;
    if !text.is_empty() {
        let l = ts.layout(text, a, inner);
        w = w.max(l.w.ceil());
        h += l.h.ceil();
    }
    if !en.is_empty() {
        let l = ts.layout(en, b, inner);
        w = w.max(l.w.ceil());
        if h > 0.0 {
            h += gap;
        }
        h += l.h.ceil();
    }
    if w <= 0.0 {
        return (0.0, 0.0);
    }
    (w + 2.0 * px, h + 2.0 * py)
}

pub struct Layer {
    pub id: u64,
    pub opacity: Anim,
    pub dx: Anim,
    pub dy: Anim,
    pub scale: Anim,
    /// Scale centre relative to the node's top-left (DIPs).
    pub origin: (f32, f32),
    /// Extra room around the node for its shadow (DIPs).
    pub margin: f32,
    pub dirty: bool,
    /// Part of the layer to redraw (DIPs, window coordinates); `dirty` = all of it.
    pub dirty_rect: Option<Rect>,
    pub closing: bool,
    sent_px: (i32, i32, u32, u32),
    sent_gen: [u32; 4],
}

pub struct Node {
    pub kind: Kind,
    pub style: Style,
    pub children: Vec<Id>,
    pub parent: Option<Id>,
    pub rect: Rect,
    pub shown: bool,
    pub enabled: bool,
    pub name: String,
    pub tip: String,
    pub hover: Anim,
    pub press: Anim,
    /// Soft fade-in after a change (`set_text_soft`: the speed chip during a hold); 1 = fully there.
    pub fade: Anim,
    pub layer: Option<Layer>,
    pub focusable: bool,
    /// Counts as window caption (drag to move, double-click to maximize).
    pub drag: bool,
    /// The maximize button (Windows 11 shows its snap layouts over it).
    pub maxbtn: bool,
    /// A layer that covers the UI under it like a menu does (also when it is see-through: only the picture shows
    /// through it): its corner radius; 0 = not such a layer. (The edit mode's buttons panel.)
    pub hole: f32,
    alive: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Ev {
    Click(Id),
    Toggle(Id, bool),
    Value(Id, f32),
    Text(Id),
    Submit(Id),
    Select(Id, usize),
    Menu(Id, u32),
    MenuClosed(Id),
    /// A dialog closed: (dialog, button index); usize::MAX = cancelled (Esc).
    Dialog(Id, usize),
    /// Right-click or the context-menu key over a node (DIPs).
    Context(Id, f32, f32),
    /// A key box got a new key combination (or was cleared).
    Keys(Id),
    /// A colour pad pressed or dragged at (x, y), 0..1 across it.
    Pad(Id, f32, f32),
    /// A colour pad let go (one undo step per drag).
    PadDone(Id),
    /// A slider let go after a press or drag.
    SliderDone(Id),
}

/// An open modal dialog: everything outside `card` is dimmed and ignores the mouse and keyboard.
pub struct Modal {
    pub card: Id,
    pub dim: Id,
    pub buttons: Vec<Id>,
    prev_focus: Option<Id>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Cursor {
    Arrow,
    IBeam,
    Hand,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum HitKind {
    Client,
    Caption,
    MaxButton,
}

/// One compositor hover highlight: which node, its slot on the render thread, its opacity (0..1).
struct HoverOv {
    node: Id,
    slot: u64,
    op: Anim,
    sent: u32,
}

pub struct Ui {
    pub nodes: Vec<Node>,
    free: Vec<Id>,
    pub root: Id,
    pub overlay: Id,
    pub theme: Theme,
    pub text: TextSys,
    pub w: f32,
    pub h: f32,
    pub scale: f32,
    pub layout_dirty: bool,
    pub base_dirty: bool,
    /// Drawing done (tests): the whole window's base, whole layers, parts of layers, the layers' names drawn whole.
    pub draws: (u64, u64, u64),
    pub draws_whole: Vec<String>,
    pub a11y_dirty: bool,
    /// Sliders whose arrow keys step by their own amount (the volume slider: 5, like the volume keys).
    pub key_steps: Vec<(Id, f32)>,
    pub hot: Option<Id>,
    pub captured: Option<Id>,
    pub focus: Option<Id>,
    pub focus_visible: bool,
    pub mouse: (f32, f32),
    pub mouse_in: bool,
    pub events: Vec<Ev>,
    pub open_menu: Option<Id>,
    /// The next character typed is the Space that just pressed a button.
    drop_char: bool,
    /// The button of a `Pair` row a click or key picked (read by `menu_choose`).
    pub menu_pair_pick: Option<u32>,
    pub modal: Option<Modal>,
    tip_wait: Option<(Id, f64)>,
    /// A tooltip for one row of an icon-only rail: shown to the right of that row.
    tip_row: Option<Rect>,
    /// The open menu's row the pointer is on, for its tip (any row, greyed ones too).
    menu_tip_at: Option<(Id, usize)>,
    /// What lights up inside a control under the pointer (a menu row's small buttons, a grid's tiles, a text box's x):
    /// (the control, which one in it, how lit), each fading in and out like the buttons.
    lits: Vec<(Id, u32, Anim)>,
    tip_node: Option<Id>,
    /// When a tip last closed by itself moving on (`set_hot`).
    tip_off: f64,
    /// The video's time bar (its line grows a little when pointed at) and, on the edge line, the time under the pointer.
    pub seek: Option<Id>,
    pub seek_at: Option<(f32, String)>,
    /// The bar's play button while the big one in the middle shows: it doesn't glow (one glow at a time).
    pub no_glow: Option<Id>,
    /// Labels a click works on (the time: what is left; the Info pane's values).
    pub click_labels: Vec<Id>,
    toasts: Vec<(Id, f64)>,
    next_layer: u64,
    /// Hover highlights run by the compositor (no app-drawn frames while they fade).
    hovers: Vec<HoverOv>,
    hover_slot: u64,
    hovers_dirty: bool,
    /// false = hover highlights drawn by the app as before (`--app-hover`, for comparisons).
    pub comp_hover: bool,
    /// Brightest value (0-1) of the picture behind see-through Settings; 1 = assume a white frame (until the
    /// per-picture measurement comes with the real decode path in phase 1b).
    pub backdrop_bright: f32,
    /// Marked text (Settings search: the words that matched), per label / switch: UTF-16 (start, length) ranges.
    pub marks: std::collections::HashMap<Id, Vec<(u32, u32)>>,
    /// Wrapped labels with their lines centred (the practice page).
    pub centred: std::collections::HashSet<Id>,
    pub cursor: Cursor,
    /// Where the frosted-glass picture is drawn (image id, rect).
    pub glass: Option<(u32, Rect)>,
    /// The picture on screen (bitmap id, its upright size) for the look cards' live previews.
    pub preview: Option<(u32, f32, f32)>,
    last_click: (f64, f32, f32, Option<Id>, u32),
    pub frame_no: u64,
    pub wake: f64,
    pub caret_blink: f64,
    /// Save the next frame as a PNG.
    pub shot: Option<String>,
    /// While painting a layer partly: only nodes touching this rect are drawn.
    pub paint_clip: Option<Rect>,
    /// While painting: bounds of the nodes whose animations are still running.
    pub paint_active: Option<Rect>,
    /// Tests: what the last `lint` looked at (texts, controls).
    pub lint_seen: (usize, usize),
    /// Tests: every different text the last `lint` saw on screen (icons left out), in drawing order.
    pub lint_words: Vec<String>,
    /// Count of layer redraws that drew only a part (tests).
    pub partial_draws: u64,
    /// The player whose picture is shown over the stage's picture (the viewer sets it), and what was last sent.
    pub video_live: Option<std::sync::Arc<crate::player::PShared>>,
    video_sent: Option<(u64, crate::player::Place, bool)>,
    /// Where the stage's picture was last drawn: (its rect unturned, angle now, angle it turns to, stage) DIPs.
    pub image_place: Option<(Rect, f32, f32, Rect)>,
    /// The picture's box the video's dim (Fill::Scrim) was last drawn for.
    scrim_for: Option<(f32, f32, f32, f32, f32)>,
    /// The node whose picture is the file on screen (the video's place, the glass, the preview come from it only;
    /// None = any picture, the demo). 5 Dec 2026: the trim bar's filmstrip pictures took the video's place (the
    /// playing video went into one 75 x 44 tile and the viewer showed a still: the picture stayed on one frame).
    pub stage: Option<Id>,
    /// A song's cover picture (its card's Image): it places the glass like the stage does (was found by its name,
    /// which a language switch changes).
    pub cover_img: Option<Id>,
    /// Frosted glass over a playing video: a recent frame (picture id) blurred instead of the stage's poster.
    pub glass_override: Option<u32>,
    /// The glass was last painted live over the video (`gfx::VIDEO_GLASS`): when the video's picture comes or goes,
    /// the glass is painted again.
    pub glass_live: bool,
    /// Rounded window corners (pixels; 0 = square): the viewer decides, the renderer clips.
    pub window_round: f32,
    /// Full screen: nothing of what lies behind the window shows beside the picture (`Fill::Window`).
    pub full: bool,
    /// The window's inside in pixels (set by the window on every size change).
    pub win_px: (i32, i32),
    /// The part of the window the UI lives in (x, y, w, h in pixels; None = all of it). The mini player (13 Dec 2026):
    /// its window is a fixed square and the picture's shape is this box inside it, so a new shape is drawn in the
    /// same frame as the new picture instead of waiting for the window to change size (`apply_view`).
    pub view_px: Option<(i32, i32, i32, i32)>,
    /// Where the UI's (0, 0) is in the window, in pixels (the view's corner; the renderer moves everything there).
    pub origin_px: (i32, i32),
    /// The next frame starts a fade through the window's colour (gfx `Frame::cover`).
    pub cover_next: Option<(f32, crate::util::Color)>,
    /// The glass's picture when it is not live (the stage's blurred picture).
    pub glass_still: u32,
    /// The pointer is hidden over the picture (a video plays with the bars faded).
    pub hide_cursor: bool,
    /// Nothing drags the window (the edit mode: the name pill and the top bars are bars to arrange there).
    pub no_caption: bool,
    /// Round 6 (6 Dec 2026): a part of the window where the drag strip doesn't move the window (the crop frame lies
    /// there: its top line and corners were in the strip, and grabbing them moved the window).
    pub caption_hole: Option<Rect>,
    /// The next frame is drawn but held back until the window says so (`gfx::Msg::Flush`): the window is about to
    /// take a new shape by itself.
    pub hold_next: bool,
    /// Messages (toasts) let clicks through to what is under them (the edit mode: one over the card kept "Done"
    /// out of reach for its three seconds).
    pub toasts_through: bool,
    /// The edit mode's guide lines: the x of the upright one, the y of the level one, and the boxes they must not
    /// be drawn across (the bars: a line through a see-through bar struck through its text).
    pub edit_guides: (Option<f32>, Option<f32>, Vec<Rect>),
    /// Menus opening upward stop here (DIPs): under the window's top bar (the viewer sets it per look; 8 = none).
    pub menu_top: f32,
    /// No messages (the mini player: a message would cover the small picture).
    pub no_toasts: bool,
    /// Messages at the bottom instead (Settings: its header sits where they would).
    pub toasts_low: bool,
    /// The open menus' shapes last cut out of the layers under them.
    holes_sent: Vec<(Rect, f32)>,
    /// The compositor's blur on the playing video (frosted Settings), DIPs; 0 = none.
    pub video_blur: f32,
    video_blur_sent: f32,
    /// The open side menu (a second Kind::Menu beside `open_menu`) and the row of the main menu it belongs to.
    pub sub_menu: Option<Id>,
    sub_of: usize,
    /// A side menu to open soon: the pointer rests on its row (item, when).
    sub_open_at: Option<(usize, f64)>,
    /// The pointer left the side menu's row over other rows, heading for the side menu: those rows are deaf until
    /// then; if it is still on one of them, that row takes over.
    sub_grace: Option<f64>,
    prev_mouse: (f32, f32),
    /// A slider whose wheel the app handles itself (the video's time bar).
    pub wheel_skip: Option<Id>,
    /// The slider that took the last wheel step and when (`anim::now`): the app keeps a scroll that is still going on
    /// with it when the pointer slides off (round 4, 6 Dec 2026: the volume)
    pub wheel_slider: Option<(Id, f64)>,
    /// A slider's own wheel step (the volume slider: 5 a notch like its keys and the speaker; was 10, audit item 18).
    pub wheel_steps: Vec<(Id, f32)>,
    /// Parts of a notch not used yet (touchpads and free-spinning wheels send tenths of a notch) and when the last came.
    wheel_rest: f32,
    wheel_rest_t: f64,
    /// The last key combination a key box took (virtual key, Shift, Ctrl, Alt): read on Ev::Keys.
    pub last_key: Option<(u16, bool, bool, bool)>,
    /// Tips when pointing at a button (Settings > Buttons).
    pub tips_on: bool,
    /// A-B loop band: the time bars it shows on (the time bar, the edge line), A and B as parts of the video (0..1).
    pub ab_band: Option<(Vec<Id>, f32, Option<f32>)>,
    /// Where the video's chapters begin, as parts of it (0..1): the time bar's line has a small gap there.
    pub chapters: Vec<f32>,
    /// The play / pause sign changing (1.x's morph, phase 5): the sign it was and the change's progress 0 -> 1.
    pub icon_swap: Vec<(Id, char, Anim)>,
    /// The time bar along the window's bottom edge (Ink, every mini player): a slider drawn as a thin line that grows
    /// with a thumb and the time when the pointer comes near (paint.rs `edge_seek`). (its node, the line's thickness
    /// at rest: 0 = unseen until pointed at, the time text "1:23 / 4:56")
    pub edge: Option<(Id, f32, String)>,
    /// The last Ev::Context came from the keyboard (the menu key, Shift+F10), not from the right button.
    pub context_kb: bool,
    /// A page that lies over the picture with its own dark layer (Settings): glass inside it does not draw the
    /// blurred picture again (it would undo the page's dark layer: the side list went bright, 1 Dec 2026).
    pub glass_page: Option<Id>,
}

/// The edge time bar's room at each end when grown (DIPs): the thumb fits inside the window.
pub const EDGE_END: f32 = 12.0;

fn dummy() -> Node {
    Node {
        kind: Kind::Spacer,
        style: Style::leaf(),
        children: Vec::new(),
        parent: None,
        rect: Rect::default(),
        shown: true,
        enabled: true,
        name: String::new(),
        tip: String::new(),
        hover: Anim::new(0.0),
        press: Anim::new(0.0),
        fade: Anim::new(1.0),
        layer: None,
        focusable: false,
        drag: false,
        maxbtn: false,
        hole: 0.0,
        alive: true,
    }
}

impl Ui {
    pub fn new(theme: Theme, text: TextSys) -> Ui {
        let mut ui = Ui {
            drop_char: false,
            nodes: Vec::new(),
            free: Vec::new(),
            root: 0,
            overlay: 0,
            theme,
            text,
            w: 800.0,
            h: 600.0,
            scale: 1.0,
            layout_dirty: true,
            base_dirty: true,
            draws: (0, 0, 0),
            draws_whole: Vec::new(),
            a11y_dirty: true,
            key_steps: Vec::new(),
            hot: None,
            captured: None,
            focus: None,
            focus_visible: false,
            mouse: (-1.0, -1.0),
            mouse_in: false,
            events: Vec::new(),
            open_menu: None,
            menu_pair_pick: None,
            modal: None,
            tip_wait: None,
            tip_row: None,
            menu_tip_at: None,
            lits: Vec::new(),
            tip_node: None,
            tip_off: f64::NEG_INFINITY,
            seek: None,
            seek_at: None,
            no_glow: None,
            click_labels: Vec::new(),
            toasts: Vec::new(),
            next_layer: 1,
            hovers: Vec::new(),
            hover_slot: 0,
            hovers_dirty: false,
            comp_hover: !crate::util::flag("--app-hover"),
            backdrop_bright: 1.0,
            marks: std::collections::HashMap::new(),
            centred: std::collections::HashSet::new(),
            cursor: Cursor::Arrow,
            glass: None,
            preview: None,
            last_click: (0.0, 0.0, 0.0, None, 0),
            frame_no: 0,
            wake: f64::INFINITY,
            caret_blink: 0.53,
            shot: None,
            paint_clip: None,
            paint_active: None,
            lint_seen: (0, 0),
            lint_words: Vec::new(),
            partial_draws: 0,
            video_live: None,
            video_sent: None,
            image_place: None,
            scrim_for: None,
            stage: None,
            cover_img: None,
            glass_override: None,
            glass_live: false,
            window_round: 0.0,
            full: false,
            win_px: (0, 0),
            view_px: None,
            origin_px: (0, 0),
            cover_next: None,
            glass_still: 0,
            ab_band: None,
            chapters: Vec::new(),
            icon_swap: Vec::new(),
            edge: None,
            context_kb: false,
            glass_page: None,
            last_key: None,
            wheel_skip: None,
            wheel_slider: None,
            wheel_steps: Vec::new(),
            wheel_rest: 0.0,
            wheel_rest_t: 0.0,
            sub_menu: None,
            sub_of: 0,
            sub_open_at: None,
            sub_grace: None,
            prev_mouse: (-1.0, -1.0),
            tips_on: true,
            video_blur: 0.0,
            video_blur_sent: 0.0,
            holes_sent: Vec::new(),
            menu_top: 8.0,
            no_toasts: false,
            toasts_low: false,
            hide_cursor: false,
            no_caption: false,
            caption_hole: None,
            hold_next: false,
            toasts_through: false,
            edit_guides: (None, None, Vec::new()),
        };
        ui.nodes.push(Node { kind: Kind::Panel { fill: Fill::Window, radius: 0.0, edge: false, shadow: false }, style: Style::stack(), ..dummy() });
        ui.root = 0;
        ui.overlay = ui.add(0, Kind::Spacer, Style::stack().fill().abs(Align::Stretch, Align::Stretch, 0.0, 0.0));
        ui
    }

    // ---------------------------------------------------------------- tree

    pub fn add(&mut self, parent: Id, kind: Kind, style: Style) -> Id {
        let focusable = matches!(&kind, Kind::Rich(r) if r.press) || matches!(
            kind,
            Kind::Button { .. } | Kind::Slider { .. } | Kind::Switch { .. } | Kind::TextBox(_) | Kind::List { .. } | Kind::Dropdown { .. } | Kind::Segmented { .. } | Kind::KeyBox { .. } | Kind::Swatch { .. } | Kind::LookCard { .. } | Kind::ColorPad { .. }
        );
        let n = Node { kind, style, parent: Some(parent), focusable, ..dummy() };
        let id = if let Some(id) = self.free.pop() {
            self.nodes[id] = n;
            id
        } else {
            self.nodes.push(n);
            self.nodes.len() - 1
        };
        // the overlay stays the last child of the root (on top)
        let ch = &mut self.nodes[parent].children;
        if parent == self.root && self.overlay != 0 {
            // (its own place: something put behind it by hand made everything after it land above the overlay, and
            // tooltips and menus came out behind the word card until FastViewer closed; 22 Dec 2026)
            let ov = self.overlay;
            let at = ch.iter().position(|&k| k == ov).unwrap_or(ch.len());
            ch.insert(at, id);
        } else {
            ch.push(id);
        }
        self.structure_changed();
        id
    }

    pub fn remove(&mut self, id: Id) {
        if id == self.root || !self.nodes[id].alive {
            return;
        }
        if self.nodes[id].layer.is_none() {
            self.touch(id); // the place it was drawn
        }
        if let Some(p) = self.nodes[id].parent {
            self.nodes[p].children.retain(|&c| c != id);
        }
        let mut stack = vec![id];
        while let Some(n) = stack.pop() {
            stack.extend(self.nodes[n].children.clone());
            for s in [&mut self.hot, &mut self.captured, &mut self.focus, &mut self.open_menu, &mut self.tip_node, &mut self.sub_menu, &mut self.cover_img] {
                if *s == Some(n) {
                    *s = None;
                }
            }
            // (a slider's own wheel step goes with it: the id is used again for something else: review 12 Dec)
            self.wheel_steps.retain(|w| w.0 != n);
            self.key_steps.retain(|k| k.0 != n);
            self.centred.remove(&n);
            self.nodes[n] = Node { alive: false, ..dummy() };
            self.free.push(n);
        }
        self.structure_changed();
    }

    pub fn structure_changed(&mut self) {
        self.layout_dirty = true;
        self.base_dirty = true;
        self.a11y_dirty = true;
    }

    pub fn n(&self, id: Id) -> &Node {
        &self.nodes[id]
    }
    pub fn nm(&mut self, id: Id) -> &mut Node {
        &mut self.nodes[id]
    }
    pub fn alive(&self, id: Id) -> bool {
        id < self.nodes.len() && self.nodes[id].alive
    }

    /// Gives a node its own compositor layer.
    pub fn make_layer(&mut self, id: Id, margin: f32) {
        let lid = self.next_layer;
        self.next_layer += 1;
        self.nodes[id].layer = Some(Layer {
            id: lid,
            opacity: Anim::new(1.0),
            dx: Anim::new(0.0),
            dy: Anim::new(0.0),
            scale: Anim::new(1.0),
            origin: (0.0, 0.0),
            margin,
            dirty: true,
            dirty_rect: None,
            closing: false,
            sent_px: (0, 0, 0, 0),
            sent_gen: [u32::MAX; 4],
        });
        self.base_dirty = true;
    }
    /// Takes a node's own layer away again: it is drawn on the surface of the layer it lies in (or the base).
    pub fn drop_layer(&mut self, id: Id) {
        if !self.alive(id) || self.nodes[id].layer.is_none() {
            return;
        }
        self.nodes[id].layer = None;
        let mut cur = self.nodes[id].parent;
        while let Some(c) = cur {
            if let Some(l) = self.nodes[c].layer.as_mut() {
                l.dirty = true;
                break;
            }
            cur = self.nodes[c].parent;
        }
        self.base_dirty = true;
        self.touch(id);
    }
    pub fn layer(&mut self, id: Id) -> &mut Layer {
        self.nodes[id].layer.as_mut().expect("not a layer")
    }

    pub fn show(&mut self, id: Id, on: bool) {
        if self.nodes[id].shown != on {
            self.touch(id);
            self.nodes[id].shown = on;
            self.structure_changed();
        }
    }
    pub fn set_name(&mut self, id: Id, name: &str, tip: &str) {
        self.nodes[id].name = name.into();
        self.nodes[id].tip = tip.into();
        self.a11y_dirty = true;
    }

    /// Marks the part of the surface a node is drawn on as needing a redraw (a layer's own root: all of it).
    pub fn touch(&mut self, id: Id) {
        if self.alive(id) {
            let b = self.paint_bounds(id);
            self.touch_area(id, b);
        }
    }

    /// Marks `area` (DIPs) of the surface that `id` is drawn on.
    pub fn touch_area(&mut self, id: Id, area: Rect) {
        let mut cur = Some(id);
        while let Some(c) = cur {
            if !self.alive(c) {
                return;
            }
            if let Some(l) = self.nodes[c].layer.as_mut() {
                if c == id {
                    l.dirty = true;
                } else if !l.dirty {
                    l.dirty_rect = Some(l.dirty_rect.map(|d| d.union(&area)).unwrap_or(area));
                }
                return;
            }
            cur = self.nodes[c].parent;
        }
        self.base_dirty = true;
    }

    /// Everything a node may draw: its rect plus focus ring and anti-aliasing, plus its shadow.
    pub fn paint_bounds(&self, id: Id) -> Rect {
        let n = &self.nodes[id];
        let extra = match n.kind {
            Kind::Panel { shadow: true, .. } => 30.0,
            Kind::Button { look: BtnLook::Halo, .. } => 4.0 + 80.0 * n.rect.w.min(n.rect.h) / 64.0,
            Kind::Button { look: BtnLook::Disc, .. } => 26.0,
            Kind::Slider { .. } if self.theme.slider == crate::theme::SliderStyle::Glow => 12.0,
            Kind::Button { look: BtnLook::Orb, .. } => 18.0,
            Kind::Menu { .. } | Kind::Toast { .. } | Kind::Tooltip { .. } => 34.0,
            _ => 0.0,
        };
        let r = n.rect.inset(-4.0 - extra);
        // (the line along the window's edge says the time above itself: those words were cut to their last 3 pixels,
        // found 24 Dec 2026)
        if self.edge.as_ref().is_some_and(|e| e.0 == id) {
            return Rect::new(r.x, r.y - 36.0, r.w, r.h + 36.0);
        }
        if extra > 0.0 { Rect::new(r.x, r.y, r.w, r.h + extra * 0.4) } else { r }
    }

    pub fn changed(&mut self, id: Id) {
        self.touch(id);
        self.a11y_dirty = true;
    }

    /// Like `set_text`, but the new text fades in softly (no popup, nothing else moves).
    pub fn set_text_soft(&mut self, id: Id, s: &str) {
        let same = match &self.nodes[id].kind {
            Kind::Label { text, .. } => text == s,
            Kind::Button { label, .. } => label == s,
            _ => true,
        };
        if same {
            return;
        }
        self.set_text(id, s);
        let ms = self.theme.motion.ms(self.theme.motion.normal);
        let f = &mut self.nodes[id].fade;
        if ms > 0.0 {
            f.set(0.25);
            f.to(1.0, ms, Curve::Out3);
        }
        self.changed(id);
    }

    pub fn set_text(&mut self, id: Id, s: &str) {
        let mut ch = false;
        match &mut self.nodes[id].kind {
            Kind::Label { text, .. } | Kind::Toast { text, .. } | Kind::Tooltip { text } => {
                if text != s {
                    *text = s.into();
                    ch = true;
                }
            }
            Kind::Button { label, .. } | Kind::Switch { label, .. } => {
                if label != s {
                    *label = s.into();
                    ch = true;
                }
            }
            _ => {}
        }
        if ch {
            self.layout_dirty = true;
            self.changed(id);
        }
    }
    pub fn set_icon(&mut self, id: Id, g: char) {
        let pp = |c: char| c == '\u{E768}' || c == '\u{E769}';
        let mut was = None;
        if let Kind::Button { icon, .. } = &mut self.nodes[id].kind {
            if *icon != Some(g) {
                was = *icon;
                *icon = Some(g);
                self.changed(id);
            }
        }
        // play <-> pause: the old sign shrinks away while the new one grows in (paint.rs); none without animations
        // (finished ones go; a running one goes only when this button's sign really changes again: the same sign set
        // again mid-way, as the video bar does often, must not cut it short; phase 5 review)
        let changed = was.is_some();
        self.icon_swap.retain(|(i, _, a)| !(changed && *i == id) && a.peek() < 1.0);
        if let Some(old) = was.filter(|o| pp(*o) && pp(g)) {
            if self.theme.motion.mode != crate::theme::MotionMode::Off && self.nodes[id].rect.w > 0.0 {
                let mut a = Anim::new(0.0);
                a.to(1.0, self.theme.motion.ms(self.theme.motion.fast).max(90.0), Curve::Out3);
                self.icon_swap.push((id, old, a));
            }
        }
    }
    pub fn set_value(&mut self, id: Id, v: f32, animate: bool) {
        let ms = self.theme.motion.ms(self.theme.motion.fast);
        let (w, s) = (self.nodes[id].rect.w - 20.0, self.scale);
        if let Kind::Slider { value, min, max, shown, .. } = &mut self.nodes[id].kind {
            let v = v.clamp_ok(*min, *max);
            if *value != v {
                // a jump that moves the thumb less than half a pixel is not drawn (a playing time bar: ~25 redraws
                // a second instead of one per screen refresh); the value itself is always exact
                let span = (*max - *min).max(1e-6);
                let px = ((v - shown.peek()) / span * w * s).abs();
                let tiny = !animate && shown.done() && px < 0.5;
                *value = v;
                if tiny {
                    return;
                }
                if animate { shown.to(v, ms, Curve::Out3) } else { shown.set(v) }
                self.changed(id);
            }
        }
    }
    /// Progress line: Some(0..1) (or the file index with segments), None = busy.
    pub fn set_progress(&mut self, id: Id, v: Option<f32>) {
        let ms = self.theme.motion.ms(self.theme.motion.normal);
        if let Kind::Progress { value, shown, .. } = &mut self.nodes[id].kind {
            if *value != v {
                if let Some(v) = v {
                    if value.is_some() { shown.to(v, ms, Curve::Out3) } else { shown.set(v) }
                }
                *value = v;
                self.changed(id);
            }
        }
    }

    // ---------------------------------------------------------------- layout

    /// Sizes the UI to its view (or the whole window) at this scale.
    pub fn apply_view(&mut self, scale: f32) {
        let (x, y, w, h) = self.view_px.unwrap_or((0, 0, self.win_px.0, self.win_px.1));
        if self.origin_px != (x, y) {
            self.origin_px = (x, y);
            self.base_dirty = true;
        }
        self.resize(w.max(1) as f32 / scale, h.max(1) as f32 / scale, scale);
    }

    pub fn resize(&mut self, w: f32, h: f32, scale: f32) {
        if (w, h, scale) != (self.w, self.h, self.scale) {
            self.w = w;
            self.h = h;
            self.scale = scale;
            self.layout_dirty = true;
            self.base_dirty = true;
            self.a11y_dirty = true;
        }
    }

    pub fn layout(&mut self) {
        self.layout_dirty = false;
        // a message keeps to where messages go NOW: one shown before All files / Settings opened stayed at the top,
        // over the search box (agent round, 19 Dec 2026; `--toast-place-old` = before)
        if !self.toasts.is_empty() && !crate::util::flag("--toast-place-old") {
            let place = if self.toasts_low { (Align::End, 28.0) } else { (Align::Start, self.menu_top + 6.0) };
            for i in 0..self.toasts.len() {
                let t = self.toasts[i].0;
                if self.alive(t) {
                    if let Some(a) = self.nodes[t].style.abs.as_mut() {
                        if a.v != place.0 || a.y != place.1 {
                            a.v = place.0;
                            a.y = place.1;
                            a.y2 = place.1;
                        }
                    }
                }
            }
        }
        let r = Rect::new(0.0, 0.0, self.w, self.h);
        // nodes that move or change size mark their old and new place (arrange); a layer that moves is redrawn whole
        self.arrange(self.root, r);
    }

    /// Natural size of a node given the space it may use.
    pub fn measure(&mut self, id: Id, aw: f32, ah: f32) -> (f32, f32) {
        let n = &self.nodes[id];
        if !n.shown {
            return (0.0, 0.0);
        }
        let st = n.style.clone();
        let fixed = |s: Size| if let Size::Px(v) = s { Some(v) } else { None };
        let (fw, fh) = (fixed(st.w), fixed(st.h));
        if let (Some(w), Some(h)) = (fw, fh) {
            return (w, h);
        }
        let (pw, ph) = (st.pad[0] + st.pad[2], st.pad[1] + st.pad[3]);
        let iw = (fw.unwrap_or(aw).min(st.max_w) - pw).max(0.0);
        let ih = (fh.unwrap_or(ah) - ph).max(0.0);
        let (mut w, mut h) = if self.nodes[id].children.is_empty() || matches!(self.nodes[id].kind, Kind::Scroll(_)) && false {
            self.intrinsic(id, iw, ih)
        } else {
            let kids: Vec<Id> = self.nodes[id].children.iter().copied().filter(|&c| self.nodes[c].shown && self.nodes[c].style.abs.is_none()).collect();
            let gaps = st.gap * kids.len().saturating_sub(1) as f32;
            let (mut sw, mut sh, mut mw, mut mh) = (0.0f32, 0.0f32, 0.0f32, 0.0f32);
            // a row measures its fixed children first; the Fill ones get what is left, so text in them wraps at
            // the width it will really have (else a label beside a control measured one line and drew three)
            let row = st.dir == Dir::Row;
            let mut fills = Vec::new();
            for &c in &kids {
                if let (true, Size::Fill(f)) = (row, self.nodes[c].style.w) {
                    fills.push((c, f));
                    continue;
                }
                let (cw, ch) = self.measure(c, iw, ih);
                sw += cw;
                sh += ch;
                mw = mw.max(cw);
                mh = mh.max(ch);
            }
            if !fills.is_empty() {
                let rem = (iw - sw - gaps).max(0.0);
                let total: f32 = fills.iter().map(|f| f.1).sum::<f32>().max(0.0001);
                for (c, f) in fills {
                    let (cw, ch) = self.measure(c, rem * f / total, ih);
                    sw += cw;
                    sh += ch;
                    mw = mw.max(cw);
                    mh = mh.max(ch);
                }
            }
            let (iw2, ih2) = self.intrinsic(id, iw, ih);
            match st.dir {
                Dir::Row => ((sw + gaps).max(iw2), mh.max(ih2)),
                Dir::Col => (mw.max(iw2), (sh + gaps).max(ih2)),
                Dir::Stack => (mw.max(iw2), mh.max(ih2)),
            }
        };
        w += pw;
        h += ph;
        (fw.unwrap_or(w).min(st.max_w), fh.unwrap_or(h))
    }

    /// Size of a leaf's own content (without padding).
    fn intrinsic(&mut self, id: Id, aw: f32, _ah: f32) -> (f32, f32) {
        let t = self.theme.clone();
        let ch = t.control_h;
        match &self.nodes[id].kind {
            Kind::Label { text, role, wrap } => {
                let mut st = role_style(&t, *role);
                st.wrap = *wrap;
                // capital headings are measured as drawn (upper case is wider)
                let text = if *role == TextRole::Heading && t.heading_caps > 0.0 { text.to_uppercase() } else { text.clone() };
                let l = self.text.layout(&text, st, if *wrap { aw } else { f32::INFINITY });
                (l.w.ceil().min(aw.max(0.0)), l.h.ceil())
            }
            Kind::Button { label, icon, look, .. } => {
                let has_icon = icon.is_some();
                if label.is_empty() {
                    let w = if matches!(look, BtnLook::Caption | BtnLook::CaptionClose) { 46.0 } else { ch + 8.0 };
                    return (w, ch);
                }
                if *look == BtnLook::Link {
                    // "text<US>link": the text wraps and the link word follows its last word
                    let (disp, _) = link_text(label);
                    let mut st = role_style(&t, TextRole::Secondary);
                    st.wrap = true;
                    let l = self.text.layout(&disp, st, if aw.is_finite() { aw.max(40.0) } else { f32::INFINITY });
                    return ((l.w.ceil() + 2.0).min(if aw.is_finite() { aw } else { f32::INFINITY }), l.h.ceil());
                }
                let label = label.clone();
                let l = self.text.layout(&label, t.body, f32::INFINITY);
                let w = 12.0 + if has_icon { 16.0 + 8.0 } else { 0.0 } + l.w.ceil() + 12.0;
                (w.max(if *look == BtnLook::Subtle { 0.0 } else { 96.0 }), ch)
            }
            Kind::Rich(r) => {
                let r = r.clone();
                let (_, w, h) = rich_lay(&mut self.text, &t, &r, if aw.is_finite() { aw } else { 100_000.0 });
                (w, h)
            }
            Kind::Subs { text, en, size, .. } => {
                let (text, en, size) = (text.clone(), en.clone(), *size);
                subs_measure(&mut self.text, &t, &text, &en, size, aw)
            }
            Kind::Slider { .. } => (160.0, ch),
            Kind::Swatch { .. } => (28.0, 28.0),
            Kind::LookCard { .. } => (140.0, 124.0),
            Kind::ColorPad { mode: 0, .. } => (220.0, 150.0),
            Kind::ColorPad { .. } => (220.0, 16.0),
            Kind::Switch { label, .. } => {
                let label = label.clone();
                let lw = if label.is_empty() { 0.0 } else { self.text.layout(&label, t.body, f32::INFINITY).w.ceil() + 12.0 };
                (t.switch_w + lw, ch)
            }
            Kind::TextBox(_) => (220.0, ch),
            Kind::List { rail: true, items, row, .. } => (220.0, items.len() as f32 * row),
            Kind::List { .. } => (220.0, 200.0),
            Kind::Grid(g) => (200.0, if g.strip { g.tile + 12.0 } else { 200.0 }),
            Kind::Menu { items, min_w, .. } => {
                let (items, min_w) = (items.clone(), *min_w);
                let mut w: f32 = 0.0;
                let mut h = 2.0 * t.menu_pad;
                let checks = items.iter().any(|i| matches!(i.kind, ItemKind::Check(_)));
                for it in &items {
                    h += it.height(t.item_h);
                    let lw = self.text.layout(&it.label, t.body, f32::INFINITY).w;
                    let kw = match &it.kind {
                        ItemKind::Sub(_) => 28.0,
                        ItemKind::Pair(ch) => ch.len() as f32 * 50.0 + 12.0,
                        _ if it.key.is_empty() => 0.0,
                        _ => self.text.layout(&it.key, t.caption, f32::INFINITY).w + 32.0,
                    };
                    w = w.max(2.0 * t.menu_pad + 12.0 + 28.0 + lw + kw + if checks { 24.0 } else { 0.0 } + 12.0);
                }
                (w.max(t.menu_w.min(self.w - 16.0)).max(min_w).ceil(), h)
            }
            Kind::Dropdown { options, .. } => {
                let options = options.clone();
                let mw = options.iter().map(|o| self.text.layout(o, t.body, f32::INFINITY).w).fold(0.0, f32::max);
                ((12.0 + mw + 12.0 + 16.0 + 10.0).ceil().max(96.0), if t.pills { 34.0 } else { ch })
            }
            Kind::Segmented { options, .. } => {
                let options = options.clone();
                let mw = options.iter().map(|o| self.text.layout(o, t.body, f32::INFINITY).w).fold(0.0, f32::max);
                (((mw + 28.0).ceil() * options.len() as f32 + 6.0).ceil(), if t.pills { 34.0 } else { ch })
            }
            Kind::KeyBox { .. } => (160.0, if t.pills { 34.0 } else { ch }),
            Kind::Progress { .. } => (160.0, t.progress_h),
            Kind::Toast { text, .. } => {
                let text = text.clone();
                // 12 clear of the window's sides in a narrow window (its text ends in "...")
                let room = (self.w - 24.0 - 60.0).clamp(60.0, 520.0);
                let mut st = t.body;
                st.wrap = true;
                let l = self.text.layout(&text, st, room);
                ((16.0 + 16.0 + 12.0 + l.w.ceil() + 16.0).min(self.w - 24.0), (l.h.ceil() + 28.0).max(48.0))
            }
            Kind::Tooltip { text } => {
                let text = text.clone();
                let mut st = t.caption;
                st.wrap = true;
                let l = self.text.layout(&text, st, 320.0);
                (l.w.ceil() + 16.0, l.h.ceil() + 12.0)
            }
            _ => (0.0, 0.0),
        }
    }

    fn arrange(&mut self, id: Id, r: Rect) {
        let old = self.nodes[id].rect;
        if old != r {
            if self.nodes[id].layer.is_some() {
                self.nodes[id].layer.as_mut().unwrap().dirty = true;
            } else {
                let b = self.paint_bounds(id);
                self.nodes[id].rect = r;
                let nb = self.paint_bounds(id);
                let area = if old.w == 0.0 && old.h == 0.0 { nb } else { b.union(&nb) };
                self.touch_area(id, area);
            }
        }
        self.nodes[id].rect = r;
        if !self.nodes[id].shown {
            return;
        }
        let st = self.nodes[id].style.clone();
        let inner = Rect::new(r.x + st.pad[0], r.y + st.pad[1], (r.w - st.pad[0] - st.pad[2]).max(0.0), (r.h - st.pad[1] - st.pad[3]).max(0.0));
        let kids: Vec<Id> = self.nodes[id].children.clone();
        // scroll views: one column of any height, moved by the scroll offset
        if let Kind::Scroll(_) = self.nodes[id].kind {
            let off = if let Kind::Scroll(s) = &self.nodes[id].kind { s.offset.peek() } else { 0.0 };
            let mut y = inner.y - off;
            let mut total = 0.0;
            for (i, &c) in kids.iter().enumerate() {
                if !self.nodes[c].shown {
                    continue;
                }
                let (_, ch) = self.measure(c, inner.w, f32::INFINITY);
                let ch = if let Size::Px(v) = self.nodes[c].style.h { v } else { ch };
                self.arrange(c, Rect::new(inner.x, y, inner.w, ch));
                let g = if i + 1 < kids.len() { st.gap } else { 0.0 };
                y += ch + g;
                total += ch + g;
            }
            if let Kind::Scroll(s) = &mut self.nodes[id].kind {
                s.max = (total - inner.h).max(0.0);
                // (scrolled to the end and the page got shorter or the window higher: empty room stayed below: second code
                // review, L6; twice is enough, the offset is inside then)
                if s.thumb_drag.is_none() && s.offset.target() > s.max + 0.5 {
                    s.offset.set(s.max);
                    self.arrange(id, r);
                }
            }
            return;
        }
        let flow: Vec<Id> = kids.iter().copied().filter(|&c| self.nodes[c].shown && self.nodes[c].style.abs.is_none()).collect();
        match st.dir {
            Dir::Row | Dir::Col => {
                let row = st.dir == Dir::Row;
                let main = if row { inner.w } else { inner.h };
                let cross = if row { inner.h } else { inner.w };
                let mut sizes = Vec::with_capacity(flow.len());
                let (mut used, mut weights) = (0.0f32, 0.0f32);
                for &c in &flow {
                    let s = if row { self.nodes[c].style.w } else { self.nodes[c].style.h };
                    let v = match s {
                        Size::Px(v) => v,
                        Size::Fill(wt) => {
                            weights += wt;
                            0.0
                        }
                        Size::Auto => {
                            let m = if row { self.measure(c, inner.w, inner.h).0 } else { self.measure(c, inner.w, inner.h).1 };
                            m
                        }
                    };
                    used += v;
                    sizes.push(v);
                }
                let gaps = st.gap * flow.len().saturating_sub(1) as f32;
                // more than the row can hold: its one-line labels (a long file name) give up room, the longest first,
                // and end in "..." (buttons and pills never run over each other or off the window)
                if row && used + gaps > main + 0.5 {
                    let shrink: Vec<usize> = flow
                        .iter()
                        .enumerate()
                        .filter(|&(_, &c)| matches!(self.nodes[c].kind, Kind::Label { wrap: false, .. }) && matches!(self.nodes[c].style.w, Size::Auto))
                        .map(|(i, _)| i)
                        .collect();
                    let total: f32 = shrink.iter().map(|&i| sizes[i]).sum();
                    if total > 0.0 {
                        let take = (used + gaps - main).min(total);
                        let mut s: Vec<f32> = shrink.iter().map(|&i| sizes[i]).collect();
                        s.sort_by(|a, b| b.partial_cmp(a).unwrap_or(std::cmp::Ordering::Equal));
                        // the width every shrinking label is capped at
                        let mut level = 0.0;
                        let mut acc = 0.0;
                        for k in 0..s.len() {
                            acc += s[k];
                            let next = s.get(k + 1).copied().unwrap_or(0.0);
                            if acc - (k as f32 + 1.0) * next >= take {
                                level = (acc - take) / (k as f32 + 1.0);
                                break;
                            }
                        }
                        for &i in &shrink {
                            let v = sizes[i].min(level.floor()).max(0.0);
                            used -= sizes[i] - v;
                            sizes[i] = v;
                        }
                    }
                }
                let left = (main - used - gaps).max(0.0);
                for (i, &c) in flow.iter().enumerate() {
                    let s = if row { self.nodes[c].style.w } else { self.nodes[c].style.h };
                    if let Size::Fill(wt) = s {
                        sizes[i] = left * wt / weights.max(0.0001);
                        if row {
                            sizes[i] = sizes[i].min(self.nodes[c].style.max_w);
                        }
                    }
                }
                let total: f32 = sizes.iter().sum::<f32>() + gaps;
                let mut pos = match st.justify {
                    Align::Center => (main - total) / 2.0,
                    Align::End => main - total,
                    _ => 0.0,
                }
                .max(0.0)
                    + if row { inner.x } else { inner.y };
                for (i, &c) in flow.iter().enumerate() {
                    let cs = if row { self.nodes[c].style.h } else { self.nodes[c].style.w };
                    let csize = match cs {
                        Size::Px(v) => v.min(cross),
                        Size::Fill(_) => cross,
                        Size::Auto if st.align == Align::Stretch => cross,
                        Size::Auto => {
                            let m = if row { self.measure(c, sizes[i], inner.h).1 } else { self.measure(c, inner.w, inner.h).0 };
                            m.min(cross)
                        }
                    };
                    // max_w also caps a child stretched or filling across a column (the Settings list stays 620 wide)
                    let csize = if row { csize } else { csize.min(self.nodes[c].style.max_w) };
                    let cstart = if row { inner.y } else { inner.x };
                    let co = match st.align {
                        Align::Center => (cross - csize) / 2.0,
                        Align::End => cross - csize,
                        _ => 0.0,
                    };
                    let rr = if row { Rect::new(pos, cstart + co, sizes[i], csize) } else { Rect::new(cstart + co, pos, csize, sizes[i]) };
                    self.arrange(c, snap(rr));
                    pos += sizes[i] + st.gap;
                }
            }
            Dir::Stack => {
                for &c in &flow {
                    let rr = self.place(c, inner, Abs { h: st.align, v: st.align, x: 0.0, y: 0.0, x2: 0.0, y2: 0.0 });
                    self.arrange(c, rr);
                }
            }
        }
        let abs_kids: Vec<Id> = kids.iter().copied().filter(|&c| self.nodes[c].shown && self.nodes[c].style.abs.is_some()).collect();
        for c in abs_kids {
            let a = self.nodes[c].style.abs.unwrap();
            let rr = self.place(c, inner, a);
            self.arrange(c, rr);
        }
    }

    fn place(&mut self, c: Id, inner: Rect, a: Abs) -> Rect {
        let st = self.nodes[c].style.clone();
        let (mw, mh) = if matches!(st.w, Size::Auto) || matches!(st.h, Size::Auto) { self.measure(c, inner.w, inner.h) } else { (0.0, 0.0) };
        let w = match st.w {
            Size::Px(v) => v,
            Size::Fill(_) => inner.w - a.x - a.x2,
            Size::Auto if a.h == Align::Stretch => inner.w - a.x - a.x2,
            Size::Auto => mw.min(inner.w),
        }
        .min(st.max_w);
        let h = match st.h {
            Size::Px(v) => v,
            Size::Fill(_) => inner.h - a.y - a.y2,
            Size::Auto if a.v == Align::Stretch => inner.h - a.y - a.y2,
            Size::Auto => mh.min(inner.h),
        };
        let x = match a.h {
            Align::Start | Align::Stretch => inner.x + a.x,
            Align::Center => inner.cx() - w / 2.0 + a.x,
            Align::End => inner.r() - w - a.x,
        };
        let y = match a.v {
            Align::Start | Align::Stretch => inner.y + a.y,
            Align::Center => inner.cy() - h / 2.0 + a.y,
            Align::End => inner.b() - h - a.y,
        };
        snap(Rect::new(x, y, w.max(0.0), h.max(0.0)))
    }

    // ---------------------------------------------------------------- hit-testing

    fn hittable(&self, id: Id) -> bool {
        let n = &self.nodes[id];
        match &n.kind {
            Kind::Panel { fill, .. } => !matches!(fill, Fill::None | Fill::Scrim | Fill::ScrimTop | Fill::ScrimBottom | Fill::Divider | Fill::Shade(_) | Fill::EditVeil | Fill::EditFrame(_) | Fill::DropRing | Fill::EditMark | Fill::EditGrid | Fill::EditGuide | Fill::EditGrip | Fill::Trim(_) | Fill::Crop(_)) && id != self.root || n.drag,
            Kind::Label { .. } if self.click_labels.contains(&id) => true,
            Kind::Label { .. } | Kind::Spacer | Kind::Image { .. } | Kind::Peek { .. } | Kind::Tooltip { .. } => n.drag || !n.tip.is_empty(),
            Kind::Toast { .. } => !self.toasts_through,
            Kind::Rich(r) => r.press,
            _ => true,
        }
    }

    /// A press on this node belongs to the UI (anything but the picture itself, and the subtitles on it: a click there is
    /// for a word, or, with the words off, for the picture).
    pub fn interactive(&self, id: Id) -> bool {
        !matches!(self.nodes[id].kind, Kind::Image { .. } | Kind::Subs { .. })
    }

    /// Topmost interactive node under a point.
    pub fn hit(&self, x: f32, y: f32) -> Option<Id> {
        let h = self.hit_in(self.root, x, y);
        match &self.modal {
            // a dialog is open: only it (and an open menu or toast above it) takes the mouse; the dim layer eats the rest
            Some(m) if !h.map(|h| self.is_inside(h, m.card) || self.open_menu.map(|o| self.is_inside(h, o)).unwrap_or(false)).unwrap_or(false) => Some(m.dim),
            _ => h,
        }
    }
    fn hit_in(&self, id: Id, x: f32, y: f32) -> Option<Id> {
        let n = &self.nodes[id];
        if !n.shown || !n.alive {
            return None;
        }
        let (mut x, mut y) = (x, y);
        if let Some(l) = &n.layer {
            if l.closing || l.opacity.target() < 0.01 {
                return None;
            }
            x -= l.dx.peek();
            y -= l.dy.peek();
        }
        if matches!(n.kind, Kind::Scroll(_)) && !n.rect.contains(x, y) {
            return None;
        }
        for &c in n.children.iter().rev() {
            if let Some(h) = self.hit_in(c, x, y) {
                return Some(h);
            }
        }
        if n.rect.contains(x, y) && self.hittable(id) { Some(id) } else { None }
    }

    /// For WM_NCHITTEST: caption areas move the window.
    pub fn hit_kind(&self, x: f32, y: f32) -> HitKind {
        match self.hit(x, y) {
            Some(id) if self.nodes[id].maxbtn => HitKind::MaxButton,
            Some(id) if self.nodes[id].drag && !self.no_caption && !self.caption_hole.map(|r| r.contains(x, y)).unwrap_or(false) => HitKind::Caption,
            _ => HitKind::Client,
        }
    }

    // ---------------------------------------------------------------- input

    fn set_hot(&mut self, h: Option<Id>) {
        if h == self.hot {
            return;
        }
        let ms = self.theme.motion.ms(self.theme.motion.fast);
        if let Some(o) = self.hot.filter(|&o| self.alive(o)) {
            self.light(o, None);
            if self.comp_hover_k(o).is_some() {
                self.set_hover_ov(o, 0.0, ms);
            } else {
                self.nodes[o].hover.to(0.0, ms, Curve::Out3);
                if let Kind::List { hot, .. } = &mut self.nodes[o].kind {
                    *hot = None;
                }
                if let Kind::Grid(g) = &mut self.nodes[o].kind {
                    g.hot = None;
                }
                self.touch(o);
            }
        }
        if let Some(n) = h {
            if self.comp_hover_k(n).is_some() {
                self.set_hover_ov(n, 1.0, ms * 0.6);
            } else {
                self.nodes[n].hover.to(1.0, ms * 0.6, Curve::Out3);
                self.touch(n);
            }
        }
        self.hot = h;
        // one tip is open (or closed just now, over the gap between two buttons): the next one comes at once, like
        // Windows' own toolbars (`--tip-next-old` = 0.6 s for every button)
        let tip_open = (self.tip_node.is_some() || anim::now() - self.tip_off < 0.35) && !crate::util::flag("--tip-next-old");
        self.hide_tip();
        if let Some(n) = h {
            // a text (the file's name) shows its whole self as a tip only when it is cut short with "..." (1.x: "full
            // name as a tooltip when shortened"), whatever the buttons' tip setting; buttons follow the setting
            let show = match &self.nodes[n].kind {
                Kind::Label { .. } if !self.click_labels.contains(&n) => self.label_cut(n),
                _ => self.tips_on,
            };
            if !self.nodes[n].tip.is_empty() && self.captured.is_none() && show {
                self.tip_wait = Some((n, anim::now() + if tip_open { 0.0 } else { 0.6 }));
            }
        }
    }

    /// True if a one-line label is cut short ("...") at its present width.
    pub fn label_cut(&mut self, n: Id) -> bool {
        let (text, role, w) = match &self.nodes[n].kind {
            Kind::Label { text, role, wrap: false } => (text.clone(), *role, self.nodes[n].rect.w),
            _ => return false,
        };
        let mut st = role_style(&self.theme, role);
        st.wrap = false;
        let full = self.text.layout(&text, st, 100_000.0).w;
        full > w + 0.75
    }

    /// `key` in `id` lights up, whatever else is lit in it goes out: with the buttons' own times and curve (`set_hot`).
    pub fn light(&mut self, id: Id, key: Option<u32>) {
        let ms = self.theme.motion.ms(self.theme.motion.fast);
        let nodes = &self.nodes;
        self.lits.retain(|l| nodes.get(l.0).is_some_and(|n| n.alive) && !(l.2.target() == 0.0 && l.2.done()));
        let mut any = false;
        for l in self.lits.iter_mut().filter(|l| l.0 == id && Some(l.1) != key && l.2.target() != 0.0) {
            l.2.to(0.0, ms, Curve::Out3);
            any = true;
        }
        if let Some(k) = key {
            if !self.lits.iter().any(|l| l.0 == id && l.1 == k) {
                self.lits.push((id, k, Anim::new(0.0)));
            }
            if let Some(l) = self.lits.iter_mut().find(|l| l.0 == id && l.1 == k && l.2.target() != 1.0) {
                l.2.to(1.0, ms * 0.6, Curve::Out3);
                any = true;
            }
        }
        if any {
            self.touch(id);
        }
    }

    /// How lit `key` in `id` is now (0..1), and whether it is on its way out.
    pub fn lit(&self, id: Id, key: u32) -> (f32, bool) {
        self.lits.iter().find(|l| l.0 == id && l.1 == key).map(|l| (l.2.get(), l.2.target() == 0.0)).unwrap_or((0.0, true))
    }

    /// The small button of a menu row under the pointer (Make smoother [2x] [4x]): its choice's id.
    fn pair_under(&self, id: Id) -> Option<u32> {
        let Kind::Menu { items, hot: Some(h), scroll, .. } = &self.nodes[id].kind else { return None };
        let it = items.get(*h).filter(|i| i.enabled)?;
        let ItemKind::Pair(ch) = &it.kind else { return None };
        let (r, ih, pad) = (self.nodes[id].rect, self.theme.item_h, self.theme.menu_pad);
        let top = r.y + pad + items[..*h].iter().map(|i| i.height(ih)).sum::<f32>() - scroll.offset.peek();
        let ((x, y), (dy, dx)) = (self.mouse, self.layer_offset(id));
        pair_rects(Rect::new(r.x, top, r.w, it.height(ih)), pad, ch.len()).iter().position(|b| b.inset(-3.0).contains(x - dx, y - dy)).map(|k| ch[k].0)
    }

    pub fn mouse_move(&mut self, x: f32, y: f32) {
        self.prev_mouse = self.mouse;
        self.mouse = (x, y);
        self.mouse_in = true;
        if let Some(c) = self.captured.filter(|&c| self.alive(c)) {
            self.drag(c, x, y);
            return;
        }
        let h = self.hit(x, y);
        self.set_hot(h);
        // over a text box's clear button: the arrow, and the button's hover follows the pointer
        let (cur, touch) = match h.map(|h| (&self.nodes[h].kind, self.nodes[h].rect)) {
            Some((Kind::TextBox(tb), r)) if tb.clear_rect(r).is_some() => (if tb.clear_rect(r).map(|c| c.contains(x, y)).unwrap_or(false) { Cursor::Arrow } else { Cursor::IBeam }, h),
            Some((Kind::TextBox(_), _)) => (Cursor::IBeam, None),
            Some((Kind::Label { .. }, _)) if h.is_some_and(|h| self.click_labels.contains(&h)) => (Cursor::Hand, None),
            _ => (Cursor::Arrow, None),
        };
        self.cursor = cur;
        if let Some(id) = touch {
            let on = cur == Cursor::Arrow;
            self.light(id, on.then_some(0));
            self.touch(id);
        }
        if let Some(h) = h {
            self.hover_inside(h, x, y);
            if matches!(self.nodes[h].kind, Kind::Menu { .. }) {
                let on = self.pair_under(h);
                self.light(h, on);
            }
        }
    }

    fn hover_inside(&mut self, id: Id, x: f32, y: f32) {
        let ms = self.theme.motion.ms(self.theme.motion.fast);
        let r = self.nodes[id].rect;
        let (dy, _) = self.layer_offset(id);
        let y = y - dy;
        let (ih, pad) = (self.theme.item_h, self.theme.menu_pad);
        let sub_rect = self.sub_menu.filter(|&s| self.nodes[s].alive).map(|s| self.nodes[s].rect);
        // a menu row's tip (a greyed row says why; agent round, 19 Dec 2026), soon after resting on it
        let menu_tip = if let Kind::Menu { items, scroll, .. } = &self.nodes[id].kind {
            let so = scroll.offset.peek();
            let mut row_at = None;
            let mut yy = r.y + pad;
            for (i, it) in items.iter().enumerate() {
                let h = it.height(ih);
                if y + so >= yy && y + so < yy + h {
                    row_at = Some((i, yy - so, h));
                    break;
                }
                yy += h;
            }
            let tip_now = row_at.map(|(i, _, _)| (id, i));
            let tip = row_at.map(|(i, ry, h)| (items[i].tip.clone(), Rect::new(r.x, ry, r.w, h))).filter(|t| !t.0.is_empty());
            Some((tip_now, tip))
        } else {
            None
        };
        if let Some((tip_now, tip)) = menu_tip {
            if tip_now != self.menu_tip_at {
                self.menu_tip_at = tip_now;
                if self.tip_wait.is_some_and(|(o, _)| o == id) || self.tip_node.is_some() {
                    self.tip_wait = None;
                    self.hide_tip();
                }
                if let Some((text, rr)) = tip {
                    self.nodes[id].tip = text;
                    self.tip_row = Some(rr);
                    self.tip_wait = Some((id, anim::now() + 0.45));
                }
            }
        }
        match &mut self.nodes[id].kind {
            Kind::Menu { items, hot, hot_y, scroll, .. } => {
                let y = y + scroll.offset.peek();
                // Over a divider, heading or the padding the highlight stays where it is, so moving to an item in
                // another group glides there too (was: it vanished in the gap and jumped).
                let found = menu_item_at(items, r.y + pad, ih, y);
                let new = found.map(|f| f.0);
                let is_main = self.open_menu == Some(id);
                let is_sub_row = new.map(|n| matches!(items[n].kind, ItemKind::Sub(_))).unwrap_or(false);
                let pair_row = new.is_some_and(|n| matches!(items[n].kind, ItemKind::Pair(_)));
                // a side menu is open and the pointer is on another row of the main menu: on its way to the side
                // menu (inside the wedge from where it was to the side menu's near corners) those rows stay deaf
                if is_main && new.is_some() && new != *hot {
                    if let Some(sr) = sub_rect {
                        if new != Some(self.sub_of) {
                            let (px, py) = self.prev_mouse;
                            if aims_at(px, py, x, self.mouse.1, sr) {
                                self.sub_grace = Some(anim::now() + 0.35);
                                return;
                            }
                        }
                    }
                }
                if new.is_some() && new != *hot {
                    let fy = found.unwrap().1;
                    if hot.is_none() { hot_y.set(fy) } else { hot_y.to(fy, ms, Curve::Out3) }
                    *hot = new;
                    self.touch(id);
                    if is_main {
                        self.sub_grace = None;
                        // another row: an open side menu goes; a side-menu row opens its menu after a moment
                        if self.sub_menu.is_some() && new != Some(self.sub_of) {
                            self.close_sub();
                        }
                        self.sub_open_at = if is_sub_row && !(self.sub_menu.is_some() && new == Some(self.sub_of)) { Some((new.unwrap(), anim::now() + 0.14)) } else { None };
                    }
                } else if is_main && new.is_some() && new == Some(self.sub_of) {
                    self.sub_grace = None;
                }
                // (4d) a row with small buttons (Make smoother [2x] [4x]): the one under the pointer lights up
                if pair_row {
                    self.touch(id);
                }
            }
            Kind::List { items, hot, scroll, hot_y, row, .. } => {
                let row = *row;
                let i = ((y - r.y + scroll.offset.peek()) / row).floor();
                let new = if i >= 0.0 && (i as usize) < items.len() { Some(i as usize) } else { None };
                if new != *hot {
                    if let Some(n) = new {
                        if hot.is_none() { hot_y.set(n as f32 * row) } else { hot_y.to(n as f32 * row, ms * 0.6, Curve::Out3) }
                    }
                    *hot = new;
                    // an icon-only rail: the row's name shows beside it, soon after pointing at it
                    let tip = new.filter(|_| r.w < ICON_RAIL).map(|n| (items[n].clone(), Rect::new(r.x, r.y + n as f32 * row - scroll.offset.peek(), r.w, row)));
                    self.touch(id);
                    if r.w < ICON_RAIL {
                        self.hide_tip();
                        if let Some((text, rr)) = tip {
                            self.nodes[id].tip = text;
                            self.tip_row = Some(rr);
                            self.tip_wait = Some((id, anim::now() + 0.25));
                        }
                    }
                }
            }
            Kind::Scroll(s) => {
                s.bar.to(1.0, ms, Curve::Out3);
                self.touch(id);
            }
            Kind::Grid(g) => {
                let new = g.index_at(r, x, y);
                if new != g.hot {
                    g.hot = new;
                    // a long name cut with "..." shows whole when pointed at
                    let tip = new.map(|i| g.tiles[i].name.clone()).unwrap_or_default();
                    let gr = g.tile_box(r, new);
                    self.hide_tip();
                    self.nodes[id].tip = tip;
                    if new.is_some() {
                        self.tip_row = Some(gr);
                        self.tip_wait = Some((id, anim::now() + 0.7));
                    } else {
                        self.tip_wait = None;
                    }
                    self.light(id, new.map(|i| i as u32));
                    self.touch(id);
                }
            }
            _ => {}
        }
    }

    /// Hover highlight run by the compositor for this node: the strength of the theme's hover colour, or None (the app
    /// draws it). Only plain fills qualify: the highlight lies over the control's content, which looks the same as
    /// under it because the hover colour is the text colour at low alpha.
    pub fn comp_hover_k(&self, id: Id) -> Option<f32> {
        let n = &self.nodes[id];
        if !self.comp_hover || !n.enabled {
            return None;
        }
        match &n.kind {
            // a look whose bar icons change colour when pointed at (Midnight: grey -> white) draws its hovers itself
            Kind::Button { look: BtnLook::Subtle | BtnLook::Caption, .. } if self.theme.control_text != self.theme.control_hover_text => None,
            Kind::Button { look: BtnLook::Subtle | BtnLook::Caption, .. } => Some(1.0),
            Kind::Button { look: BtnLook::Standard, .. } => Some(0.5),
            Kind::Dropdown { .. } | Kind::KeyBox { .. } => Some(0.7),
            Kind::Segmented { .. } => Some(0.4),
            _ => None,
        }
    }

    fn set_hover_ov(&mut self, id: Id, target: f32, ms: f32) {
        let i = match self.hovers.iter().position(|h| h.node == id) {
            Some(i) => i,
            None if target == 0.0 => return,
            None => {
                self.hover_slot += 1;
                self.hovers.push(HoverOv { node: id, slot: self.hover_slot, op: Anim::new(0.0), sent: u32::MAX });
                self.hovers.len() - 1
            }
        };
        self.hovers[i].op.to_comp(target, ms, Curve::Out3);
        self.hovers_dirty = true;
    }

    /// The compositor hover highlights for this frame (faded-out ones and ones of gone nodes are dropped).
    fn hover_msgs(&mut self, fno: u32, active: &mut bool) -> Vec<HoverMsg> {
        let s = self.scale;
        let mut out = Vec::with_capacity(self.hovers.len());
        let mut i = 0;
        while i < self.hovers.len() {
            let id = self.hovers[i].node;
            let mut shown = self.alive(id);
            let mut c = Some(id);
            while let (true, Some(p)) = (shown, c) {
                shown = self.nodes[p].shown;
                c = self.nodes[p].parent;
            }
            let gone = !shown || self.comp_hover_k(id).is_none();
            let h = &self.hovers[i];
            if gone || (h.op.target() == 0.0 && h.op.done()) {
                if gone && self.alive(id) {
                    self.touch(id);
                }
                self.hovers.swap_remove(i);
                continue;
            }
            let k = self.comp_hover_k(id).unwrap();
            // owner layer (0 = base) and the scroll views that clip it
            let r = self.nodes[id].rect;
            let (mut layer, mut org, mut clip) = (0u64, (0i32, 0i32), r);
            let mut c = self.nodes[id].parent;
            while let Some(p) = c {
                if matches!(self.nodes[p].kind, Kind::Scroll(_) | Kind::List { .. }) {
                    clip = clip.intersect(&self.nodes[p].rect);
                }
                if let Some(l) = &self.nodes[p].layer {
                    (layer, org) = (l.id, (l.sent_px.0, l.sent_px.1));
                    break;
                }
                c = self.nodes[p].parent;
            }
            let t = &self.theme;
            let radius = match &self.nodes[id].kind {
                Kind::Button { look: BtnLook::Caption, .. } => 0.0,
                _ if t.pills => r.h.min(r.w) / 2.0,
                _ => t.r_small,
            } * s;
            let color = match &self.nodes[id].kind {
                Kind::Button { look: BtnLook::Caption, .. } => t.caption_hover.alpha(k),
                _ => t.hover.alpha(k),
            };
            let (x0, y0) = ((clip.x * s).round() as i32, (clip.y * s).round() as i32);
            let (x1, y1) = ((clip.r() * s).round() as i32, (clip.b() * s).round() as i32);
            let h = &mut self.hovers[i];
            let fresh = h.op.ver != h.sent;
            if fresh && h.op.is_comp() {
                h.op.restart_now();
            }
            h.sent = h.op.ver;
            let running = !h.op.done();
            let opacity = if h.op.is_comp() && running {
                let (end, segs, dur) = h.op.comp_map(0.0, 1.0, 0.0, 1.0);
                Prop { ver: h.op.ver, value: end, anim: Some((segs, dur, end)) }
            } else if running {
                *active = true;
                Prop { ver: fno | 0x8000_0000, value: h.op.get(), anim: None }
            } else {
                Prop { ver: h.op.ver, value: h.op.peek(), anim: None }
            };
            if x1 > x0 && y1 > y0 {
                out.push(HoverMsg { slot: h.slot, layer, x: x0 - org.0, y: y0 - org.1, w: (x1 - x0) as u32, h: (y1 - y0) as u32, radius, color, edge: None, opacity, dx: Prop::default() });
            }
            i += 1;
        }
        self.switch_msgs(fno, active, &mut out);
        out
    }

    /// Owner layer (0 = base), its origin in physical pixels, and the node's rect clipped by the scroll views around it.
    fn ov_place(&self, id: Id) -> (u64, (i32, i32), Rect) {
        let (mut layer, mut org, mut clip) = (0u64, (0i32, 0i32), self.nodes[id].rect);
        let mut c = self.nodes[id].parent;
        while let Some(p) = c {
            if matches!(self.nodes[p].kind, Kind::Scroll(_) | Kind::List { .. }) {
                clip = clip.intersect(&self.nodes[p].rect);
            }
            if let Some(l) = &self.nodes[p].layer {
                (layer, org) = (l.id, (l.sent_px.0, l.sent_px.1));
                break;
            }
            c = self.nodes[p].parent;
        }
        (layer, org, clip)
    }

    pub fn shown_all(&self, id: Id) -> bool {
        let mut c = Some(id);
        while let Some(p) = c {
            if !self.alive(p) || !self.nodes[p].shown {
                return false;
            }
            c = self.nodes[p].parent;
        }
        true
    }

    /// A switch whose track and knob are compositor visuals (the toggle's spring and crossfade play without frames).
    /// Not while a scroll view cuts it (then the app draws it, clipped).
    pub fn comp_switch(&self, id: Id) -> bool {
        if !self.comp_hover || !matches!(self.nodes[id].kind, Kind::Switch { .. }) || !self.shown_all(id) {
            return false;
        }
        let (_, _, clip) = self.ov_place(id);
        let r = self.nodes[id].rect;
        clip.w >= r.w - 0.01 && clip.h >= r.h - 0.01
    }

    fn switch_msgs(&mut self, fno: u32, active: &mut bool, out: &mut Vec<HoverMsg>) {
        let s = self.scale;
        for id in 0..self.nodes.len() {
            // a toggle button's "on" fill (the icon colour switches at once)
            if self.alive(id) && self.comp_hover_k(id).is_some() && self.shown_all(id) {
                if let Kind::Button { toggle: Some(_), on, look, .. } = &self.nodes[id].kind {
                    let on = *on;
                    if on.target() > 0.0 || !on.done() {
                        let (layer, org, clip) = self.ov_place(id);
                        let r = self.nodes[id].rect;
                        let t = &self.theme;
                        let radius = if *look == BtnLook::Caption { 0.0 } else if t.pills { r.h.min(r.w) / 2.0 } else { t.r_small } * s;
                        let (x0, y0) = ((clip.x * s).round() as i32, (clip.y * s).round() as i32);
                        let (x1, y1) = ((clip.r() * s).round() as i32, (clip.b() * s).round() as i32);
                        let opacity = if !on.done() && on.is_comp() {
                            let (end, segs, dur) = on.comp_map(0.0, 1.0, 0.0, 1.0);
                            Prop { ver: on.stamp(), value: end, anim: Some((segs, dur, end)) }
                        } else if !on.done() {
                            *active = true;
                            Prop { ver: fno | 0x8000_0000, value: on.peek(), anim: None }
                        } else {
                            Prop { ver: on.stamp(), value: on.peek(), anim: None }
                        };
                        if x1 > x0 && y1 > y0 {
                            let slot = (1u64 << 61) | ((id as u64) << 2);
                            out.push(HoverMsg { slot, layer, x: x0 - org.0, y: y0 - org.1, w: (x1 - x0) as u32, h: (y1 - y0) as u32, radius, color: t.hover.alpha(1.4), edge: None, opacity, dx: Prop::default() });
                        }
                    }
                }
            }
            if !self.alive(id) || !self.comp_switch(id) {
                continue;
            }
            let (layer, org, _) = self.ov_place(id);
            let n = &self.nodes[id];
            let Kind::Switch { knob, .. } = &n.kind else { continue };
            let knob = *knob;
            let (hv, pr) = (n.hover.peek(), n.press.peek());
            if !n.hover.done() || !n.press.done() {
                *active = true;
            }
            let t = &self.theme;
            let (sw, sh) = (t.switch_w, t.switch_h);
            let r = n.rect;
            let tr = Rect::new(r.x, (r.cy() - sh / 2.0).round(), sw, sh);
            let rad = sh / 2.0;
            let (off_fill, off_edge, edge_w, off_knob) = crate::paint::switch_off_look(t);
            let kk = if t.dark { crate::util::Color::grey(0.0, 1.0) } else { crate::util::Color::grey(1.0, 1.0) };
            // knob: as paint.rs draws it at the target end, moved back by the travel (dx carries the travel)
            let target = knob.target();
            let d = sh - 8.0 + 2.0 * hv;
            let wv = d + 5.0 * pr;
            let travel = sw - sh;
            let cx = tr.x + rad + travel * target;
            let kx = (cx - wv / 2.0).clamp_ok(tr.x + 3.0, tr.r() - 3.0 - wv) - travel * target;
            let kr = Rect::new(kx, tr.cy() - d / 2.0, wv, d);
            let stamp = knob.stamp();
            let running = !knob.done();
            let prop = |a: f32, b: f32, lo: f32, hi: f32, active: &mut bool| {
                if running && knob.is_comp() {
                    let (end, segs, dur) = knob.comp_map(a, b, lo, hi);
                    Prop { ver: stamp, value: end, anim: Some((segs, dur, end)) }
                } else if running {
                    *active = true;
                    Prop { ver: fno | 0x8000_0000, value: (a + b * knob.peek()).clamp(lo, hi), anim: None }
                } else {
                    Prop { ver: stamp, value: (a + b * knob.peek()).clamp(lo, hi), anim: None }
                }
            };
            let off_op = prop(1.0, -1.0, 0.0, 1.0, active);
            let on_op = prop(0.0, 1.0, 0.0, 1.0, active);
            let dx = prop(0.0, travel * s, -s, (travel + 1.0) * s, active);
            let px = |q: &Rect| {
                let (x0, y0) = ((q.x * s).round() as i32, (q.y * s).round() as i32);
                let (x1, y1) = ((q.r() * s).round() as i32, (q.b() * s).round() as i32);
                (x0 - org.0, y0 - org.1, (x1 - x0).max(1) as u32, (y1 - y0).max(1) as u32)
            };
            let slot = |part: u64| (1u64 << 62) | ((id as u64) << 2) | part;
            let (tx, ty, tw, th) = px(&tr);
            let (kx, ky, kw, kh) = px(&kr);
            let track_fill = off_fill.mix(t.hover.alpha(1.0 + off_fill.a), hv);
            let edge = if off_edge.a > 0.0 { Some((off_edge, edge_w * s)) } else { None };
            let parts = [
                (0, (tx, ty, tw, th), rad * s, track_fill, edge, off_op.clone(), Prop::default()),
                (1, (tx, ty, tw, th), rad * s, t.fill_accent.mix(kk, 0.08 * hv), None, on_op.clone(), Prop::default()),
                (2, (kx, ky, kw, kh), kh as f32 / 2.0, off_knob, None, off_op, dx.clone()),
                (3, (kx, ky, kw, kh), kh as f32 / 2.0, crate::paint::knob_on(&t), None, on_op, dx),
            ];
            for (part, (x, y, w, h), radius, color, edge, opacity, dx) in parts {
                out.push(HoverMsg { slot: slot(part), layer, x, y, w, h, radius, color, edge, opacity, dx });
            }
        }
    }

    pub fn layer_offset(&self, id: Id) -> (f32, f32) {
        let mut cur = Some(id);
        while let Some(c) = cur {
            if let Some(l) = &self.nodes[c].layer {
                return (l.dy.peek(), l.dx.peek());
            }
            cur = self.nodes[c].parent;
        }
        (0.0, 0.0)
    }

    /// Tests: the centre of the first node with this name that is shown (its layer's slide counted), in window DIPs.
    /// Before the pointer is matched to what is under it: a part rebuilt since the last frame is laid out first (a
    /// press used to meet a rebuilt page with no place yet and go to nothing: 12 Dec, Settings > About).
    pub fn ensure_layout(&mut self) {
        if self.layout_dirty && !crate::util::flag("--no-press-layout") {
            self.layout();
        }
    }

    /// `--click-debug`: the window's top-level parts at a point, topmost first: name, shown, layer (opacity now /
    /// target, closing, slide), whether the point is inside.
    pub fn hit_report(&self, x: f32, y: f32) -> String {
        let mut out = Vec::new();
        for &c in self.nodes[self.root].children.iter().rev() {
            let n = &self.nodes[c];
            let l = n.layer.as_ref().map(|l| format!("layer {:.2}->{:.2}{} d{:.0},{:.0}", l.opacity.peek(), l.opacity.target(), if l.closing { " CLOSING" } else { "" }, l.dx.peek(), l.dy.peek())).unwrap_or_else(|| "no layer".into());
            out.push(format!("[{c} \"{}\" shown {} {l} in {} rect {:.0},{:.0} {:.0}x{:.0}]", n.name, n.shown, n.rect.contains(x, y), n.rect.x, n.rect.y, n.rect.w, n.rect.h));
        }
        format!("window {:.0}x{:.0}, layout dirty {}: {}", self.w, self.h, self.layout_dirty, out.join(" "))
    }

    /// Tests: how many node slots there are; whether `a` lies inside `b`.
    pub fn nodes_len(&self) -> usize {
        self.nodes.len()
    }
    pub fn inside(&self, a: Id, b: Id) -> bool {
        self.is_inside(a, b)
    }
    /// `fx`: where across it (0.5 = the middle; a two-way switch's options at 0.25 / 0.75).
    pub fn find_shown(&self, name: &str, fx: f32) -> Option<(f32, f32)> {
        (0..self.nodes.len()).find(|&i| self.nodes[i].alive && self.nodes[i].name == name && self.shown_all(i)).map(|i| {
            let (dy, dx) = self.layer_offset(i);
            let r = self.nodes[i].rect;
            (r.x + r.w * fx + dx, r.y + r.h / 2.0 + dy)
        })
    }

    /// Tests: nothing under the pointer (hover highlights fade).
    pub fn set_hot_none(&mut self) {
        self.set_hot(None);
    }

    pub fn mouse_leave(&mut self) {
        self.forget_menu_tip();
        self.mouse_in = false;
        if self.captured.is_none() {
            self.set_hot(None);
        }
        self.hide_tip();
    }

    /// Returns true if the press was used by the UI.
    pub fn mouse_down(&mut self, x: f32, y: f32) -> bool {
        self.mouse = (x, y);
        self.hide_tip();
        self.tip_off = f64::NEG_INFINITY; // (a press ends the round of tips)
        self.tip_wait = None;
        let h = self.hit(x, y);
        if let Some(m) = self.open_menu {
            let inside = h.map(|h| self.is_inside(h, m) || self.sub_menu.map(|s| self.is_inside(h, s)).unwrap_or(false)).unwrap_or(false);
            if !inside {
                let owner = if let Kind::Menu { owner, .. } = self.nodes[m].kind { owner } else { 0 };
                self.close_menu();
                if h == Some(owner) {
                    return true; // clicking the menu's button again just closes it
                }
                return true;
            }
        }
        self.focus_visible = false;
        let Some(id) = h else {
            self.set_focus(None);
            return false;
        };
        let now = anim::now();
        let dbl = self.last_click.3 == Some(id) && now - self.last_click.0 < 0.5 && (x - self.last_click.1).abs() < 4.0 && (y - self.last_click.2).abs() < 4.0;
        let clicks = if dbl { self.last_click.4 + 1 } else { 1 };
        self.last_click = (now, x, y, Some(id), clicks);
        if !self.nodes[id].enabled {
            return true;
        }
        self.captured = Some(id);
        if self.nodes[id].focusable {
            self.set_focus(Some(id));
        }
        let ms = self.theme.motion.ms(self.theme.motion.fast * 0.5);
        self.nodes[id].press.to(1.0, ms, Curve::Out3);
        if self.comp_hover_k(id).is_some() {
            self.set_hover_ov(id, 0.55, ms); // pressed = a lighter highlight, as the app-drawn one did
        }
        self.touch(id);
        let r = self.nodes[id].rect;
        let (ldy, ldx) = self.layer_offset(id);
        let (lx, ly) = (x - ldx, y - ldy);
        match &mut self.nodes[id].kind {
            Kind::Slider { drag, thumb, .. } => {
                *drag = true;
                thumb.to(1.0, ms, Curve::Out3);
                let v = self.slider_value_at(id, lx);
                self.slider_set(id, v, true);
            }
            Kind::TextBox(tb) => {
                if tb.clear_rect(r).map(|c| c.contains(lx, ly)).unwrap_or(false) {
                    // the clear button: empty the box (one undo step), keep typing in it
                    tb.set("");
                    tb.scroll = 0.0;
                    self.events.push(Ev::Text(id));
                } else {
                    tb.mouse_down(&mut self.text, &self.theme, r, lx, ly, clicks);
                }
            }
            Kind::Scroll(s) => {
                s.thumb_drag = scroll_thumb(r, s).filter(|t| t.contains(lx, ly) || (lx > r.r() - 12.0)).map(|_| (ly, s.offset.peek()));
            }
            Kind::List { items, sel, sel_y, scroll, row, .. } => {
                let row = *row;
                if lx > r.r() - 12.0 && scroll.max > 0.0 {
                    scroll.thumb_drag = Some((ly, scroll.offset.peek()));
                } else {
                    let i = ((ly - r.y + scroll.offset.peek()) / row).floor();
                    if i >= 0.0 && (i as usize) < items.len() && *sel == Some(i as usize) {
                        // the chosen row pressed again (the subtitle editor: go to its line again)
                        self.events.push(Ev::Click(id));
                    } else if i >= 0.0 && (i as usize) < items.len() && *sel != Some(i as usize) {
                        let i = i as usize;
                        if sel.is_none() { sel_y.set(i as f32 * row) } else { sel_y.to(i as f32 * row, self.theme.motion.ms(self.theme.motion.normal), Curve::Out3) }
                        *sel = Some(i);
                        self.events.push(Ev::Select(id, i));
                        self.a11y_dirty = true;
                    }
                }
            }
            Kind::ColorPad { .. } => {
                let (fx, fy) = (((lx - r.x) / r.w.max(1.0)).clamp(0.0, 1.0), ((ly - r.y) / r.h.max(1.0)).clamp(0.0, 1.0));
                self.events.push(Ev::Pad(id, fx, fy));
            }
            Kind::Grid(g) => {
                if !g.strip && lx > r.r() - 12.0 && g.scroll.max > 0.0 {
                    g.scroll.thumb_drag = Some((ly, g.scroll.offset.peek()));
                    g.pressed = None;
                } else {
                    g.pressed = g.index_at(r, lx, ly);
                }
            }
            Kind::Segmented { options, sel, sel_x } => {
                let n = options.len().max(1);
                let i = (((lx - r.x - 3.0) / ((r.w - 6.0) / n as f32)).floor().max(0.0) as usize).min(n - 1);
                if i != *sel {
                    *sel = i;
                    let (ms, c) = self.theme.motion.spring_or(self.theme.motion.normal);
                    sel_x.to(i as f32, ms, c);
                    self.events.push(Ev::Select(id, i));
                    self.a11y_dirty = true;
                }
            }
            _ => {}
        }
        true
    }

    fn is_inside(&self, id: Id, anc: Id) -> bool {
        let mut cur = Some(id);
        while let Some(c) = cur {
            if c == anc {
                return true;
            }
            cur = self.nodes[c].parent;
        }
        false
    }

    fn drag(&mut self, id: Id, x: f32, y: f32) {
        let r = self.nodes[id].rect;
        let (ldy, ldx) = self.layer_offset(id);
        let (lx, ly) = (x - ldx, y - ldy);
        let over = r.contains(lx, ly);
        let ms = self.theme.motion.ms(self.theme.motion.fast);
        match &mut self.nodes[id].kind {
            Kind::Slider { .. } => {
                let v = self.slider_value_at(id, lx);
                self.slider_set(id, v, false);
            }
            Kind::ColorPad { .. } => {
                let (fx, fy) = (((lx - r.x) / r.w.max(1.0)).clamp(0.0, 1.0), ((ly - r.y) / r.h.max(1.0)).clamp(0.0, 1.0));
                self.events.push(Ev::Pad(id, fx, fy));
            }
            Kind::TextBox(tb) => {
                tb.mouse_drag(&mut self.text, &self.theme, r, lx, ly);
                self.touch(id);
            }
            Kind::Scroll(s) | Kind::List { scroll: s, .. } => {
                if let Some((y0, o0)) = s.thumb_drag {
                    let thumb = scroll_thumb(r, s);
                    if let Some(t) = thumb {
                        let track = r.h - t.h;
                        let v = o0 + (ly - y0) * s.max / track.max(1.0);
                        s.offset.set(v.clamp(0.0, s.max));
                        self.layout_dirty = matches!(self.nodes[id].kind, Kind::Scroll(_));
                        self.touch(id);
                    }
                }
            }
            Kind::Grid(g) => {
                if let Some((y0, o0)) = g.scroll.thumb_drag {
                    if let Some(t) = scroll_thumb(r, &g.scroll) {
                        let track = r.h - t.h;
                        let v = o0 + (ly - y0) * g.scroll.max / track.max(1.0);
                        g.scroll.offset.set(v.clamp(0.0, g.scroll.max));
                        self.touch(id);
                    }
                }
            }
            _ => {
                // pressed look follows whether the pointer is still over the button (Windows does this)
                let p = &mut self.nodes[id].press;
                let t = if over { 1.0 } else { 0.0 };
                if p.target() != t {
                    p.to(t, ms, Curve::Out3);
                    self.touch(id);
                }
            }
        }
    }

    pub fn mouse_up(&mut self, x: f32, y: f32) {
        let Some(id) = self.captured.take() else { return };
        if !self.alive(id) {
            return;
        }
        let (ms, spring) = self.theme.motion.spring_or(self.theme.motion.normal);
        self.nodes[id].press.to(0.0, ms, spring);
        if self.comp_hover_k(id).is_some() {
            let back = if self.hot == Some(id) { 1.0 } else { 0.0 };
            let ms = self.theme.motion.ms(self.theme.motion.fast);
            self.set_hover_ov(id, back, ms);
        }
        self.touch(id);
        let (ldy, ldx) = self.layer_offset(id);
        let over = self.nodes[id].rect.contains(x - ldx, y - ldy) && self.hit(x, y) == Some(id);
        // a menu picks only on the highlighted item itself (not on a divider the highlight glided past)
        let on_menu_item = match &self.nodes[id].kind {
            Kind::Menu { items, hot, scroll, .. } => {
                let at = menu_item_at(items, self.nodes[id].rect.y + self.theme.menu_pad, self.theme.item_h, y - ldy + scroll.offset.peek()).map(|f| f.0);
                at.is_some() && at == *hot
            }
            _ => false,
        };
        let menu_rect = self.nodes[id].rect;
        match &mut self.nodes[id].kind {
            Kind::Slider { drag, thumb, .. } => {
                *drag = false;
                thumb.to(0.0, self.theme.motion.ms(self.theme.motion.fast), Curve::Out3);
                self.events.push(Ev::SliderDone(id));
            }
            Kind::TextBox(tb) => tb.drag = false,
            Kind::ColorPad { .. } => self.events.push(Ev::PadDone(id)),
            Kind::Scroll(s) | Kind::List { scroll: s, .. } => s.thumb_drag = None,
            Kind::Grid(g) => {
                let was_bar = g.scroll.thumb_drag.take().is_some();
                let r = self.nodes[id].rect;
                if let Kind::Grid(g) = &mut self.nodes[id].kind {
                    let at = g.index_at(r, x - ldx, y - ldy);
                    let p = g.pressed.take();
                    if !was_bar && over && p.is_some() && p == at {
                        self.events.push(Ev::Select(id, p.unwrap()));
                    }
                }
            }
            Kind::Menu { hot, items, scroll, .. } => {
                if over && on_menu_item {
                    if let Some(h) = *hot {
                        // a Pair row: the button under the pointer
                        if let ItemKind::Pair(ch) = &items[h].kind {
                            let r = menu_rect;
                            let top = r.y + self.theme.menu_pad + items[..h].iter().map(|it| it.height(self.theme.item_h)).sum::<f32>() - scroll.offset.peek();
                            let row = Rect::new(r.x, top, r.w, items[h].height(self.theme.item_h));
                            let (px, py) = (x - ldx, y - ldy);
                            self.menu_pair_pick = pair_rects(row, self.theme.menu_pad, ch.len()).iter().position(|b| b.inset(-3.0).contains(px, py)).map(|k| ch[k].0);
                        }
                        self.menu_choose(id, h);
                    }
                }
            }
            _ => {
                if over {
                    self.activate(id);
                }
            }
        }
        self.mouse_move(x, y);
    }

    /// The button came up unheard: a slider or a scroll bar ends where the pointer is, a button pressed before is not clicked.
    pub fn mouse_lost(&mut self, x: f32, y: f32) {
        let Some(id) = self.captured else { return };
        let holds = self.alive(id) && matches!(self.nodes[id].kind, Kind::Slider { .. } | Kind::TextBox(_) | Kind::ColorPad { .. } | Kind::Scroll(_) | Kind::List { .. });
        if holds {
            return self.mouse_up(x, y);
        }
        self.mouse_up(-1e6, -1e6);
        self.mouse_move(x, y);
    }

    /// Click / Space / Enter / screen-reader "invoke".
    pub fn activate(&mut self, id: Id) {
        if !self.alive(id) || !self.nodes[id].enabled {
            return;
        }
        let comp = self.comp_hover;
        let m = self.theme.motion.clone();
        if let Some(i) = self.modal.as_ref().and_then(|md| md.buttons.iter().position(|&b| b == id)) {
            let card = self.modal.as_ref().unwrap().card;
            self.close_dialog();
            self.events.push(Ev::Dialog(card, i));
            return;
        }
        match &mut self.nodes[id].kind {
            Kind::Dropdown { options, sel } => {
                let items: Vec<MenuItem> = options.iter().enumerate().map(|(i, o)| MenuItem::check(i as u32, o, i == *sel)).collect();
                let kb = self.focus_visible;
                self.open_menu(id, items, kb);
                return;
            }
            Kind::KeyBox { listening, .. } => {
                // (it has the focus and listens already; a click keeps it listening)
                *listening = true;
            }
            Kind::Button { toggle, on, .. } => {
                if let Some(t) = toggle {
                    *t = !*t;
                    if comp { on.to_comp(if *t { 1.0 } else { 0.0 }, m.ms(m.fast), Curve::Out3) } else { on.to(if *t { 1.0 } else { 0.0 }, m.ms(m.fast), Curve::Out3) }
                    let v = *t;
                    self.events.push(Ev::Toggle(id, v));
                } else {
                    self.events.push(Ev::Click(id));
                }
            }
            Kind::Swatch { .. } | Kind::LookCard { .. } => self.events.push(Ev::Click(id)),
            Kind::Rich(r) if r.press => self.events.push(Ev::Click(id)),
            Kind::Label { .. } if self.click_labels.contains(&id) => self.events.push(Ev::Click(id)),
            Kind::Switch { on, knob, .. } => {
                *on = !*on;
                let (ms, c) = m.spring_or(m.normal);
                if comp { knob.to_comp(if *on { 1.0 } else { 0.0 }, ms, c) } else { knob.to(if *on { 1.0 } else { 0.0 }, ms, c) }
                let v = *on;
                self.events.push(Ev::Toggle(id, v));
            }
            _ => {}
        }
        self.changed(id);
    }

    /// Visible press when activated from the keyboard.
    fn key_press_flash(&mut self, id: Id) {
        let (ms, spring) = self.theme.motion.spring_or(self.theme.motion.normal);
        self.nodes[id].press.set(1.0);
        self.nodes[id].press.to(0.0, ms, spring);
        self.touch(id);
    }

    /// The value a click at `x` on this slider sets.
    pub fn slider_at(&self, id: Id, x: f32) -> f32 {
        self.slider_value_at(id, x)
    }
    fn slider_value_at(&self, id: Id, x: f32) -> f32 {
        let r = self.nodes[id].rect;
        if let Kind::Slider { min, max, step, .. } = self.nodes[id].kind {
            let m = if self.edge.as_ref().map(|e| e.0) == Some(id) { EDGE_END } else { 10.0 };
            let t = ((x - r.x - m) / (r.w - 2.0 * m).max(1.0)).clamp(0.0, 1.0);
            let v = min + (max - min) * t;
            if step > 0.0 { (v / step).round() * step } else { v }
        } else {
            0.0
        }
    }
    fn slider_set(&mut self, id: Id, v: f32, glide: bool) {
        let old = if let Kind::Slider { value, .. } = self.nodes[id].kind { value } else { 0.0 };
        self.set_value(id, v, glide);
        let new = if let Kind::Slider { value, .. } = self.nodes[id].kind { value } else { 0.0 };
        if new != old {
            self.events.push(Ev::Value(id, new));
        }
    }

    /// Whole notches out of what the wheel sent: parts of a notch (a touchpad, a free-spinning or high-resolution
    /// wheel: 0.1 of a notch at a time) are added up until they make a whole one, as WPF did for 1.x. A change of
    /// direction or a pause of 0.5 s starts again. Lists and scroll areas take the parts as they are (smooth); every
    /// step-wise use (sliders, files, volume, zoom, time) goes through this. (Audit item 11: one swipe = dozens of steps.)
    pub fn wheel_whole(&mut self, notches: f32) -> f32 {
        let now = anim::now();
        if (self.wheel_rest != 0.0 && self.wheel_rest.signum() != notches.signum()) || now - self.wheel_rest_t > 0.5 {
            self.wheel_rest = 0.0;
        }
        self.wheel_rest_t = now;
        let total = self.wheel_rest + notches;
        // (ten tenths add up to 0.9999999: a hair of room)
        let whole = (total + total.signum() * 1e-3).trunc();
        self.wheel_rest = if whole != 0.0 { total - whole } else { total };
        if self.wheel_rest.abs() < 1e-3 {
            self.wheel_rest = 0.0;
        }
        whole
    }

    /// Mouse wheel; returns true if a control used it. `notches` is positive for up/away.
    pub fn wheel(&mut self, x: f32, y: f32, notches: f32) -> bool {
        let mut cur = self.hit(x, y);
        let ms = self.theme.motion.ms(self.theme.motion.normal);
        while let Some(c) = cur {
            match &mut self.nodes[c].kind {
                Kind::Scroll(s) | Kind::List { scroll: s, .. } | Kind::Menu { scroll: s, .. } if s.max > 0.0 => {
                    s.by(-notches * 48.0 * 1.5, ms);
                    s.bar.to(1.0, ms, Curve::Out3);
                    if matches!(self.nodes[c].kind, Kind::Scroll(_)) {
                        self.layout_dirty = true;
                    }
                    // a menu's rows moved under the pointer: the row it rested on is no longer there (its side menu
                    // opened by itself at the top, out of place; agent round, 19 Dec 2026). The next move finds the row.
                    if matches!(self.nodes[c].kind, Kind::Menu { .. }) && !crate::util::flag("--menu-scroll-old") {
                        self.sub_open_at = None;
                        if Some(c) == self.open_menu {
                            self.close_sub();
                        }
                        if let Kind::Menu { hot, .. } = &mut self.nodes[c].kind {
                            *hot = None;
                        }
                        self.forget_menu_tip();
                    }
                    self.touch(c);
                    return true;
                }
                // a menu that fits takes the wheel too (it must not switch files behind it)
                Kind::Menu { .. } => return true,
                // the grid scrolls about a row a notch (Ctrl+wheel is the app's: tile size); the strip leaves the
                // wheel to the app (next / previous file)
                Kind::Grid(g) if !g.strip => {
                    if unsafe { windows::Win32::UI::Input::KeyboardAndMouse::GetKeyState(windows::Win32::UI::Input::KeyboardAndMouse::VK_CONTROL.0 as i32) } < 0 {
                        return false;
                    }
                    let r = self.nodes[c].rect;
                    if let Kind::Grid(g) = &mut self.nodes[c].kind {
                        g.sync(r);
                        let step = g.geo(r).row_h.max(110.0);
                        g.scroll.by(-notches * step, ms);
                        g.scroll.bar.to(1.0, ms, Curve::Out3);
                    }
                    self.touch(c);
                    return true;
                }
                // a slider the app handles itself (the time bar: 5 s a notch)
                Kind::Slider { .. } if self.wheel_skip == Some(c) => return false,
                Kind::Slider { step, min, max, value, .. } => {
                    let own = self.wheel_steps.iter().find(|w| w.0 == c).map(|w| w.1);
                    let st = own.unwrap_or(if *step > 0.0 { *step } else { (*max - *min) / 20.0 });
                    let value = *value;
                    // whole notches only (a tenth of a notch each moved a whole step: audit item 11)
                    let n = self.wheel_whole(notches);
                    if n == 0.0 {
                        return true;
                    }
                    let v = value + n * st;
                    self.slider_set(c, v, true);
                    self.wheel_slider = Some((c, anim::now()));
                    return true;
                }
                _ => {}
            }
            cur = self.nodes[c].parent;
        }
        false
    }

    // ---------------------------------------------------------------- focus and keyboard

    pub fn set_focus(&mut self, f: Option<Id>) {
        if self.focus == f {
            return;
        }
        if let Some(o) = self.focus.filter(|&o| self.alive(o)) {
            if let Kind::TextBox(tb) = &mut self.nodes[o].kind {
                tb.blur();
            }
            if let Kind::KeyBox { listening, .. } = &mut self.nodes[o].kind {
                *listening = false;
            }
            self.touch(o);
        }
        self.focus = f;
        if let Some(n) = f {
            if let Kind::TextBox(tb) = &mut self.nodes[n].kind {
                tb.last_edit = anim::now();
            }
            // a shortcut box listens at once (1.x; until 1 Dec 2026 it needed a click or Enter first)
            if let Kind::KeyBox { listening, .. } = &mut self.nodes[n].kind {
                *listening = true;
            }
            self.touch(n);
        }
        self.a11y_dirty = true;
    }

    pub fn focused_textbox(&mut self) -> Option<(Id, &mut TextBox)> {
        let f = self.focus?;
        match &mut self.nodes[f].kind {
            Kind::TextBox(tb) => Some((f, tb)),
            _ => None,
        }
    }

    fn focus_order(&self, id: Id, out: &mut Vec<Id>) {
        let n = &self.nodes[id];
        if !n.shown || !n.alive || n.layer.as_ref().map(|l| l.closing || l.opacity.target() < 0.01).unwrap_or(false) {
            return;
        }
        if n.focusable && n.enabled {
            out.push(id);
        }
        for &c in &n.children {
            self.focus_order(c, out);
        }
    }

    pub fn tab(&mut self, back: bool) {
        let mut order = Vec::new();
        let scope = self.open_menu.or(self.modal.as_ref().map(|m| m.card)).unwrap_or(self.root);
        self.focus_order(scope, &mut order);
        if order.is_empty() {
            return;
        }
        let i = self.focus.and_then(|f| order.iter().position(|&o| o == f));
        let n = match (i, back) {
            (None, false) => 0,
            (None, true) => order.len() - 1,
            (Some(i), false) => (i + 1) % order.len(),
            (Some(i), true) => (i + order.len() - 1) % order.len(),
        };
        self.focus_visible = true;
        self.set_focus(Some(order[n]));
        self.ensure_visible(order[n]);
    }

    /// Scrolls a scroll view so a focused child is fully visible.
    pub fn ensure_visible(&mut self, id: Id) {
        let r = self.nodes[id].rect;
        let mut cur = self.nodes[id].parent;
        while let Some(c) = cur {
            let pr = self.nodes[c].rect;
            if let Kind::Scroll(s) = &mut self.nodes[c].kind {
                let ms = self.theme.motion.ms(self.theme.motion.normal);
                if r.y < pr.y {
                    s.by(r.y - pr.y - 8.0, ms);
                } else if r.b() > pr.b() {
                    s.by(r.b() - pr.b() + 8.0, ms);
                }
                self.layout_dirty = true;
                self.touch(c);
                return;
            }
            cur = self.nodes[c].parent;
        }
    }

    /// Keyboard. Returns true if the UI used the key (otherwise it is the app's shortcut).
    pub fn key_down(&mut self, vk: u16, shift: bool, ctrl: bool) -> bool {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        let k = VIRTUAL_KEY(vk);
        self.hide_tip();
        // (Space that presses a button doesn't also type into the box that button opens: second code review, L4)
        self.drop_char = k == VK_SPACE;
        if let Some(main) = self.open_menu {
            // keys go to the side menu while one is open
            let m = self.sub_menu.filter(|&s| self.alive(s)).unwrap_or(main);
            match k {
                VK_ESCAPE => {
                    if m != main { self.close_sub() } else { self.close_menu() }
                    return true;
                }
                VK_UP | VK_DOWN => {
                    self.focus_visible = true;
                    self.menu_move(m, if k == VK_UP { -1 } else { 1 });
                    return true;
                }
                VK_HOME | VK_END => {
                    self.menu_move(m, if k == VK_HOME { -100 } else { 100 });
                    return true;
                }
                VK_LEFT => {
                    if m != main {
                        self.close_sub();
                    }
                    return true;
                }
                VK_RIGHT => {
                    let row = match &self.nodes[m].kind {
                        Kind::Menu { items, hot: Some(h), .. } if matches!(items[*h].kind, ItemKind::Sub(_)) => Some(*h),
                        _ => None,
                    };
                    if let (Some(h), true) = (row, m == main) {
                        self.focus_visible = true;
                        self.open_sub(h, true);
                    }
                    return true;
                }
                VK_RETURN | VK_SPACE => {
                    if let Kind::Menu { hot: Some(h), .. } = self.nodes[m].kind {
                        self.focus_visible = true;
                        self.menu_choose(m, h);
                    }
                    return true;
                }
                // a Pair row: "2" / "4" pick its button with that first character (1.x's Make smoother keys)
                _ if (0x30..=0x39).contains(&vk) || (0x60..=0x69).contains(&vk) => {
                    let d = char::from(b'0' + (if vk >= 0x60 { vk - 0x60 } else { vk - 0x30 }) as u8);
                    let found = match &self.nodes[m].kind {
                        Kind::Menu { items, hot: Some(h), .. } => match &items[*h].kind {
                            ItemKind::Pair(ch) => ch.iter().find(|c| c.1.starts_with(d)).map(|c| (*h, c.0)),
                            _ => None,
                        },
                        _ => None,
                    };
                    if let Some((h, id)) = found {
                        self.menu_pair_pick = Some(id);
                        self.menu_choose(m, h);
                    }
                    return true; // (a menu is modal for keys: other digits never reach the viewer behind it)
                }
                VK_TAB => return true,
                _ => return true, // a menu is modal for keys
            }
        }
        if let Some(f) = self.focus.filter(|&f| self.alive(f) && matches!(self.nodes[f].kind, Kind::KeyBox { listening: true, .. })) {
            return self.key_capture(f, vk, shift, ctrl, false);
        }
        if k == VK_ESCAPE {
            if let Some(card) = self.modal.as_ref().map(|m| m.card) {
                self.close_dialog();
                self.events.push(Ev::Dialog(card, usize::MAX));
                return true;
            }
        }
        let ms = self.theme.motion.ms(self.theme.motion.normal);
        // (a focused node that is hidden takes no keys: the "..." button that opened the trim bar kept the focus
        // while hidden, and Space opened its menu again; the user, 6 Dec 2026)
        if let Some(f) = self.focus.filter(|&f| self.alive(f) && (self.shown_all(f) || crate::util::flag("--no-key-fix"))) {
            let r = self.nodes[f].rect;
            match &mut self.nodes[f].kind {
                Kind::Dropdown { options, sel } => {
                    let n = options.len() as i64;
                    let to = match k {
                        VK_UP | VK_LEFT => Some(*sel as i64 - 1),
                        VK_DOWN | VK_RIGHT => Some(*sel as i64 + 1),
                        VK_HOME => Some(0),
                        VK_END => Some(n - 1),
                        _ => None,
                    };
                    if let Some(t) = to {
                        let t = t.clamp(0, (n - 1).max(0)) as usize;
                        if t != *sel {
                            *sel = t;
                            self.events.push(Ev::Select(f, t));
                            self.layout_dirty = true;
                            self.changed(f);
                        }
                        self.focus_visible = true;
                        return true;
                    }
                    if k == VK_F4 {
                        self.focus_visible = true;
                        self.activate(f);
                        return true;
                    }
                }
                Kind::Segmented { options, sel, sel_x } => {
                    let n = options.len() as i64;
                    let to = match k {
                        VK_LEFT | VK_UP => Some(*sel as i64 - 1),
                        VK_RIGHT | VK_DOWN => Some(*sel as i64 + 1),
                        VK_HOME => Some(0),
                        VK_END => Some(n - 1),
                        _ => None,
                    };
                    if let Some(t) = to {
                        let t = t.clamp(0, (n - 1).max(0)) as usize;
                        if t != *sel {
                            *sel = t;
                            let (ms, c) = self.theme.motion.spring_or(self.theme.motion.normal);
                            sel_x.to(t as f32, ms, c);
                            self.events.push(Ev::Select(f, t));
                            self.changed(f);
                        }
                        self.focus_visible = true;
                        return true;
                    }
                }
                Kind::TextBox(tb) => {
                    self.drop_char = false;
                    // (AltGr is Ctrl + Alt: Polish a with a tail selected everything: second code review, L2)
                    let ctrl = ctrl && unsafe { GetKeyState(VK_MENU.0 as i32) } >= 0;
                    if k == VK_RETURN && tb.multi && !ctrl {
                        // several lines: Enter starts a new one (Ctrl+Enter submits)
                        tb.insert("\n");
                        tb.keep_caret_visible(&mut self.text, &self.theme, r);
                        self.events.push(Ev::Text(f));
                        self.a11y_dirty = true;
                        self.touch(f);
                        return true;
                    }
                    if k == VK_RETURN {
                        self.events.push(Ev::Submit(f));
                        return true;
                    }
                    if k != VK_TAB && k != VK_ESCAPE {
                        let (used, edited) = tb.key(&mut self.text, &self.theme, r, k, shift, ctrl);
                        if edited {
                            self.events.push(Ev::Text(f));
                            self.a11y_dirty = true;
                        }
                        if used {
                            self.touch(f);
                            return true;
                        }
                    }
                }
                Kind::Slider { min, max, step, value, .. } => {
                    let own = self.key_steps.iter().find(|k| k.0 == f).map(|k| k.1);
                    let st = if let Some(o) = own { o } else if *step > 0.0 { *step } else { (*max - *min) / 100.0 };
                    let v = match k {
                        VK_LEFT | VK_DOWN => Some(*value - st),
                        VK_RIGHT | VK_UP => Some(*value + st),
                        VK_PRIOR => Some(*value + st * 10.0),
                        VK_NEXT => Some(*value - st * 10.0),
                        VK_HOME => Some(*min),
                        VK_END => Some(*max),
                        _ => None,
                    };
                    if let Some(v) = v {
                        self.focus_visible = true;
                        self.slider_set(f, v, true);
                        return true;
                    }
                }
                Kind::List { items, sel, sel_y, scroll, row, .. } => {
                    let row = *row;
                    let n = items.len();
                    let cur = sel.map(|s| s as i64).unwrap_or(-1);
                    let page = (r.h / row).floor() as i64;
                    let to = match k {
                        VK_UP => Some(cur - 1),
                        VK_DOWN => Some(cur + 1),
                        VK_HOME => Some(0),
                        VK_END => Some(n as i64 - 1),
                        VK_PRIOR => Some(cur - page),
                        VK_NEXT => Some(cur + page),
                        _ => None,
                    };
                    if let Some(t) = to {
                        if n > 0 {
                            let t = t.clamp(0, n as i64 - 1) as usize;
                            if sel.is_none() { sel_y.set(t as f32 * row) } else { sel_y.to(t as f32 * row, ms, Curve::Out3) }
                            *sel = Some(t);
                            let y = t as f32 * row;
                            let o = scroll.offset.target();
                            if y < o {
                                scroll.to(y, ms);
                            } else if y + row > o + r.h {
                                scroll.to(y + row - r.h, ms);
                            }
                            self.events.push(Ev::Select(f, t));
                            self.focus_visible = true;
                            self.changed(f);
                        }
                        return true;
                    }
                }
                _ => {}
            }
            if matches!(self.nodes[f].kind, Kind::Button { .. } | Kind::Switch { .. } | Kind::Dropdown { .. } | Kind::KeyBox { .. } | Kind::Rich(_)) && (k == VK_SPACE || k == VK_RETURN) {
                self.focus_visible = true;
                self.key_press_flash(f);
                self.activate(f);
                return true;
            }
        }
        if k == VK_TAB && !ctrl {
            self.tab(shift);
            return true;
        }
        false
    }

    pub fn char_in(&mut self, ch: char) {
        // (Ctrl+Backspace arrives as 0x7F, Tab as 9: neither is something to type: second code review, L4)
        if std::mem::take(&mut self.drop_char) && ch == ' ' || ch < ' ' || ch == '\u{7f}' {
            return;
        }
        let r = self.focus.map(|f| self.nodes[f].rect).unwrap_or_default();
        if let Some((id, tb)) = self.focused_textbox() {
            tb.insert(&ch.to_string());
            let _ = r;
            self.events.push(Ev::Text(id));
            self.a11y_dirty = true;
            self.scroll_textbox(id);
        }
    }

    pub fn scroll_textbox(&mut self, id: Id) {
        let r = self.nodes[id].rect;
        if let Kind::TextBox(tb) = &mut self.nodes[id].kind {
            tb.keep_caret_visible(&mut self.text, &self.theme, r);
        }
        self.touch(id);
    }

    /// A key while a key box listens (also Alt combinations, from WM_SYSKEYDOWN).
    fn key_capture(&mut self, f: Id, vk: u16, shift: bool, ctrl: bool, alt: bool) -> bool {
        use windows::Win32::UI::Input::KeyboardAndMouse::*;
        let k = VIRTUAL_KEY(vk);
        let plain = !shift && !ctrl && !alt;
        let new = match k {
            VK_SHIFT | VK_CONTROL | VK_MENU | VK_LSHIFT | VK_RSHIFT | VK_LCONTROL | VK_RCONTROL | VK_LMENU | VK_RMENU | VK_LWIN | VK_RWIN => return true,
            VK_ESCAPE if plain => None,
            VK_TAB if !ctrl && !alt => {
                if let Kind::KeyBox { listening, .. } = &mut self.nodes[f].kind {
                    *listening = false;
                }
                self.touch(f);
                self.tab(shift);
                return true;
            }
            VK_BACK | VK_DELETE if plain => Some(String::new()),
            _ => {
                self.last_key = Some((vk, shift, ctrl, alt));
                Some(key_combo(vk, shift, ctrl, alt))
            }
        };
        if let Kind::KeyBox { listening, keys } = &mut self.nodes[f].kind {
            *listening = false;
            if let Some(n) = new {
                *keys = n;
                self.events.push(Ev::Keys(f));
            }
        }
        self.focus_visible = true;
        self.changed(f);
        true
    }

    /// WM_SYSKEYDOWN (Alt held, F10): only a listening key box takes it.
    pub fn key_sys(&mut self, vk: u16, shift: bool, ctrl: bool) -> bool {
        match self.focus.filter(|&f| self.alive(f) && matches!(self.nodes[f].kind, Kind::KeyBox { listening: true, .. })) {
            Some(f) => self.key_capture(f, vk, shift, ctrl, true),
            None => false,
        }
    }

    // ---------------------------------------------------------------- dialogs

    /// Opens a modal dialog over a dimmed window. `buttons[i]` = (label, look); Ev::Dialog(card, i) when one is
    /// pressed, i = usize::MAX on Esc. Focus starts on the first Accent button and Tab stays inside.
    pub fn dialog(&mut self, title: &str, body: &str, buttons: &[(&str, BtnLook)]) -> Id {
        self.dialog_rows(title, body, &[], buttons).0
    }

    /// A dialog with a switch row per (name, line under it), all off (phase 5's first-start card). The rows scroll
    /// when they don't fit. Returns the card and the switches.
    pub fn dialog_rows(&mut self, title: &str, body: &str, rows: &[(String, String)], buttons: &[(&str, BtnLook)]) -> (Id, Vec<Id>) {
        self.close_menu();
        if self.modal.is_some() {
            self.close_dialog();
        }
        self.hide_tip();
        let ov = self.overlay;
        let dim = self.add(ov, Kind::Panel { fill: Fill::Dim, radius: 0.0, edge: false, shadow: false }, Style::stack().abs(Align::Stretch, Align::Stretch, 0.0, 0.0));
        self.make_layer(dim, 0.0);
        let wide = if rows.is_empty() { 420.0f32 } else { 480.0 };
        let card = self.add(
            ov,
            Kind::Panel { fill: Fill::Dialog, radius: self.theme.r_dialog, edge: true, shadow: true },
            Style::col().w(Size::Px(wide.min(self.w - 32.0))).pad_all(24.0).gap(12.0).abs(Align::Center, Align::Center, 0.0, 0.0),
        );
        self.nodes[card].name = title.into();
        self.add(card, Kind::Label { text: title.into(), role: TextRole::Subtitle, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
        self.add(card, Kind::Label { text: body.into(), role: TextRole::Body, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
        let mut switches = Vec::new();
        if !rows.is_empty() {
            // as high as its rows (measured below); the list scrolls when the window is too low for all of them
            // (title, text and buttons keep ~260)
            let sc = self.add(card, Kind::Scroll(Scroller::new()), Style::col().w(Size::Fill(1.0)).h(Size::Px(120.0)).gap(4.0));
            let mut row_ids = Vec::new();
            for (name, line) in rows {
                let r = self.add(sc, Kind::Spacer, Style::row().w(Size::Fill(1.0)).gap(16.0).align(Align::Center).pad(0.0, 6.0, 0.0, 6.0));
                let col = self.add(r, Kind::Spacer, Style::col().w(Size::Fill(1.0)).gap(2.0));
                self.add(col, Kind::Label { text: name.clone(), role: TextRole::Body, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
                self.add(col, Kind::Label { text: line.clone(), role: TextRole::Secondary, wrap: true }, Style::leaf().w(Size::Fill(1.0)));
                let sw = self.add(r, Kind::Switch { on: false, label: String::new(), knob: Anim::new(0.0) }, Style::leaf());
                self.set_name(sw, name, line);
                switches.push(sw);
                row_ids.push(r);
            }
            let inner = wide.min(self.w - 32.0) - 48.0;
            let mut need = 4.0 * (row_ids.len() as f32 - 1.0).max(0.0);
            for r in row_ids {
                need += self.measure(r, inner, f32::MAX / 4.0).1;
            }
            self.nodes[sc].style.h = Size::Px(need.ceil().min((self.h - 300.0).max(120.0)));
        }
        let row = self.add(card, Kind::Spacer, Style::row().gap(8.0).pad(0.0, 12.0, 0.0, 0.0).justify(Align::End).w(Size::Fill(1.0)));
        let mut ids = Vec::new();
        for (label, look) in buttons {
            let b = self.add(row, Kind::Button { label: (*label).into(), icon: None, look: *look, toggle: None, on: Anim::new(0.0) }, Style::leaf().w(Size::Fill(1.0)));
            self.nodes[b].name = (*label).into();
            ids.push(b);
        }
        self.make_layer(card, 40.0);
        let (cw, ch) = self.measure(card, self.w, self.h);
        let mo = self.theme.motion.clone();
        {
            let l = self.layer(dim);
            l.opacity.set(0.0);
            l.opacity.to_comp(1.0, mo.ms(mo.normal), Curve::Out3);
        }
        let l = self.layer(card);
        l.origin = (cw / 2.0, ch / 2.0);
        l.opacity.set(0.0);
        l.opacity.to_comp(1.0, mo.ms(mo.normal), Curve::Out3);
        if mo.moves() {
            let (ms, cv) = mo.open_curve(mo.slow);
            l.scale.set(1.0 - 0.04 * mo.distance.clamp(0.3, 1.5));
            l.scale.to_comp(1.0, ms, cv);
        }
        let first = buttons.iter().position(|b| b.1 == BtnLook::Accent).unwrap_or(0);
        let prev_focus = self.focus;
        self.modal = Some(Modal { card, dim, buttons: ids.clone(), prev_focus });
        if self.hot.is_some() {
            self.set_hot(None);
        }
        if let Some(&b) = ids.get(first) {
            self.set_focus(Some(b));
        }
        self.a11y_dirty = true;
        (card, switches)
    }

    pub fn close_dialog(&mut self) {
        let Some(m) = self.modal.take() else { return };
        let mo = self.theme.motion.clone();
        for (id, s) in [(m.dim, 1.0), (m.card, 0.98)] {
            if !self.alive(id) {
                continue;
            }
            let l = self.layer(id);
            l.closing = true;
            l.opacity.to_comp(0.0, mo.ms(mo.fast), Curve::Out3);
            if mo.moves() && s != 1.0 {
                l.scale.to_comp(s, mo.fast, Curve::Out3);
            }
        }
        let back = m.prev_focus.filter(|&f| self.alive(f));
        self.set_focus(back);
        let (x, y) = self.mouse;
        if self.mouse_in {
            self.mouse_move(x, y);
        }
        self.a11y_dirty = true;
    }

    // ---------------------------------------------------------------- overlay: menus, toasts, tooltips

    /// Opens a menu under (or above) its button. It grows from the button and fades in.
    pub fn open_menu(&mut self, owner: Id, items: Vec<MenuItem>, from_keyboard: bool) {
        let o = self.nodes[owner].rect;
        let (ody, odx) = self.layer_offset(owner);
        let min_w = if matches!(self.nodes[owner].kind, Kind::Dropdown { .. }) { o.w } else { 0.0 };
        // a scroll view still gliding (keyboard focus scrolled the owner into view): place the menu where the owner
        // will be, not where it is this frame
        let mut settle = 0.0;
        let mut p = self.nodes[owner].parent;
        while let Some(a) = p {
            if let Kind::Scroll(s) | Kind::List { scroll: s, .. } = &self.nodes[a].kind {
                settle += s.offset.peek() - s.offset.target();
            }
            p = self.nodes[a].parent;
        }
        self.open_menu_at(owner, o.offset(odx, ody + settle), items, from_keyboard, min_w);
    }

    /// Right-click menu at a point (DIPs); it grows from the pointer.
    pub fn open_context(&mut self, owner: Id, x: f32, y: f32, items: Vec<MenuItem>, from_keyboard: bool) {
        self.open_menu_at(owner, Rect::new(x, y, 0.0, 0.0), items, from_keyboard, 0.0);
    }

    /// Right-click / context-menu key: tells the app which node it was over (Ev::Context); the app opens a menu.
    pub fn context(&mut self, x: Option<(f32, f32)>) {
        if self.open_menu.is_some() {
            self.close_menu();
        }
        self.context_kb = x.is_none();
        let (id, x, y) = match x {
            Some((x, y)) => (self.hit(x, y).unwrap_or(self.root), x, y),
            None => {
                let f = self.focus.filter(|&f| self.alive(f)).unwrap_or(self.root);
                let r = self.nodes[f].rect;
                let (dy, dx) = self.layer_offset(f);
                (f, r.x + dx + 12.0f32.min(r.w / 2.0), r.y + dy + r.h.min(self.h) / 2.0)
            }
        };
        if self.modal.as_ref().map(|m| id == m.dim).unwrap_or(false) {
            return;
        }
        self.events.push(Ev::Context(id, x, y));
    }

    /// A new menu's size, never wider than the window: one that would be (long words in a small window: the Russian
    /// video "..." menu was 399 wide in a 400 window and ran over its right edge) first leaves out its shortcut
    /// hints; if that isn't enough its rows end in "..." (2.0.0 final check; `--menu-wide-old` = as before).
    fn menu_fit(&mut self, m: Id) -> (f32, f32) {
        let (mw, h) = self.measure(m, self.w, self.h);
        let room = (self.w - 16.0).max(120.0);
        if mw <= room || crate::util::flag("--menu-wide-old") {
            return (mw, h);
        }
        if let Kind::Menu { items, .. } = &mut self.nodes[m].kind {
            for it in items.iter_mut() {
                if !matches!(it.kind, ItemKind::Sub(_) | ItemKind::Pair(_)) {
                    it.key.clear();
                }
            }
        }
        let (mw, h) = self.measure(m, self.w, self.h);
        if mw > room {
            self.nodes[m].style.w = Size::Px(room);
        }
        (mw.min(room), h)
    }

    fn open_menu_at(&mut self, owner: Id, o: Rect, items: Vec<MenuItem>, from_keyboard: bool, min_w: f32) {
        if self.open_menu.is_some() {
            self.close_menu();
        }
        // a message showing goes (a menu from the top bar would open over it)
        let now = anim::now();
        for t in self.toasts.iter_mut() {
            t.1 = t.1.min(now);
        }
        let point = o.w == 0.0 && o.h == 0.0;
        let ov = self.overlay;
        let sel = if let Kind::Dropdown { sel, .. } = self.nodes[owner].kind { Some(sel) } else { None };
        let m = self.add(ov, Kind::Menu { items, hot: None, hot_y: Anim::new(0.0), owner, min_w, scroll: Scroller::new() }, Style::leaf().abs(Align::Start, Align::Start, 0.0, 0.0));
        self.nodes[m].name = if point { fvlang::t("name.contextMenu").into() } else { fvlang::tf("name.ownerMenu", &[("name", &(self.nodes[owner].name).to_string())]) };
        let (mw, full_h) = self.menu_fit(m);
        let gap = if point { 2.0 } else { 4.0 };
        // a button in a bar: the menu clears the whole bar row (not only the button), so the bar stays visible
        // (the whole island / bar the button sits in: its layer root, e.g. Liquid Glass's two-row video island)
        let bar = {
            let mut p = self.nodes[owner].parent;
            let mut found = None;
            while let Some(a) = p {
                if self.nodes[a].layer.is_some() {
                    found = Some(self.nodes[a].rect);
                    break;
                }
                p = self.nodes[a].parent;
            }
            found.filter(|r| r.h < 140.0).or_else(|| self.nodes[owner].parent.map(|p| self.nodes[p].rect))
        };
        let o = match bar {
            Some(pr) if !point && pr.h < 140.0 && pr.h >= o.h && sel.is_none() => Rect::new(o.x, pr.y, o.w, pr.h),
            _ => o,
        };
        // a button's menu opens on its side (below a button in the upper half, above one in the lower half) and
        // never covers the button or its bar: it takes the room on that side and the rest scrolls. A right-click
        // menu: below the pointer if it fits, else above, inside the window.
        let (below, room) = if point {
            let mh = full_h.min((self.h - 16.0).max(80.0));
            (o.b() + gap + mh <= self.h - 8.0 || o.y < self.h / 2.0, self.h - 16.0)
        } else if o.cy() < self.h / 2.0 {
            (true, self.h - 12.0 - (o.b() + gap))
        } else {
            (false, o.y - gap - self.menu_top)
        };
        let mh = full_h.min(room.max(80.0));
        if mh < full_h {
            self.nodes[m].style.h = Size::Px(mh);
            if let Kind::Menu { scroll, .. } = &mut self.nodes[m].kind {
                scroll.max = full_h - mh;
            }
        }
        let x = if point && o.x + mw > self.w - 8.0 { o.x - mw } else { o.x };
        let x = x.clamp(8.0, (self.w - mw - 8.0).max(8.0));
        let y = if below { o.b() + gap } else { o.y - gap - mh };
        let top = if point && mh <= self.h - self.menu_top - 8.0 { self.menu_top } else { 8.0 };
        let y = if point { y.max(top).min((self.h - 8.0 - mh).max(top)) } else { y };
        self.nodes[m].style.abs = Some(Abs { h: Align::Start, v: Align::Start, x, y, x2: 0.0, y2: 0.0 });
        // placed now (not at the next layout), so a keyboard-chosen row is measured from the right spot
        self.nodes[m].rect = Rect::new(x, y, mw, mh);
        self.make_layer(m, 32.0);
        let mo = self.theme.motion.clone();
        let l = self.layer(m);
        l.origin = (if point { (o.x - x).clamp(0.0, mw) } else { (o.cx() - x).clamp(0.0, mw) }, if below { 0.0 } else { mh });
        l.opacity.set(0.0);
        l.opacity.to_comp(1.0, mo.ms(mo.fast), Curve::Out3);
        if mo.moves() {
            // the look's motion style: how far it travels, its curve (a springy look settles with a little overshoot)
            let (ms, cv) = mo.open_curve(mo.normal);
            l.scale.set(1.0 - 0.06 * mo.distance.clamp(0.3, 1.5));
            l.scale.to_comp(1.0, ms, cv);
            l.dy.set(mo.travel(if below { -6.0 } else { 6.0 }));
            l.dy.to_comp(0.0, ms, cv);
        }
        self.open_menu = Some(m);
        self.focus_visible = from_keyboard;
        if let Some(s) = sel {
            // a drop-down's menu starts on the chosen option
            let y = y + self.theme.menu_pad + s as f32 * self.theme.item_h;
            if let Kind::Menu { hot, hot_y, .. } = &mut self.nodes[m].kind {
                *hot = Some(s);
                hot_y.set(y);
            }
            self.menu_reveal(m, false);
        } else if from_keyboard {
            self.menu_move(m, 1);
        }
        self.a11y_dirty = true;
    }

    /// Opens the side menu of row `i` of the open menu, beside that row (on the other side if there is no room).
    /// The open menu's cut edges: (more above, more below), 0..1 (fades in over the first 12 px of scroll).
    pub fn open_menu_more(&self) -> (f32, f32) {
        match self.open_menu.filter(|&m| self.alive(m)).map(|m| &self.nodes[m].kind) {
            Some(Kind::Menu { scroll, .. }) => menu_more(scroll.offset.get(), scroll.max),
            _ => (0.0, 0.0),
        }
    }

    pub fn open_sub(&mut self, i: usize, from_keyboard: bool) {
        let Some(main) = self.open_menu else { return };
        if self.sub_menu.is_some() {
            if self.sub_of == i {
                return;
            }
            self.close_sub();
        }
        self.sub_open_at = None;
        self.sub_grace = None;
        let (items, owner, row_y) = match &self.nodes[main].kind {
            Kind::Menu { items, owner, scroll, .. } => match items.get(i).map(|it| &it.kind) {
                Some(ItemKind::Sub(sub)) => {
                    let y = self.nodes[main].rect.y + self.theme.menu_pad + items[..i].iter().map(|it| it.height(self.theme.item_h)).sum::<f32>() - scroll.offset.peek();
                    (sub.clone(), *owner, y)
                }
                _ => return,
            },
            _ => return,
        };
        if items.is_empty() {
            return;
        }
        let pr = self.nodes[main].rect;
        let ov = self.overlay;
        let m = self.add(ov, Kind::Menu { items, hot: None, hot_y: Anim::new(0.0), owner, min_w: 0.0, scroll: Scroller::new() }, Style::leaf().abs(Align::Start, Align::Start, 0.0, 0.0));
        self.nodes[m].name = fvlang::t("name.sideMenu").into();
        let (mw, full_h) = self.menu_fit(m);
        let mh = full_h.min((self.h - 16.0).max(80.0));
        if mh < full_h {
            self.nodes[m].style.h = Size::Px(mh);
            if let Kind::Menu { scroll, .. } = &mut self.nodes[m].kind {
                scroll.max = full_h - mh;
            }
        }
        // beside the row, a hair over the main menu's edge; left of it when the right has no room
        let right = pr.r() - 3.0 + mw <= self.w - 8.0 || pr.x - mw + 3.0 < 8.0;
        let x = if right { (pr.r() - 3.0).min((self.w - 8.0 - mw).max(8.0)) } else { pr.x - mw + 3.0 };
        let y = (row_y - self.theme.menu_pad).min(self.h - 8.0 - mh).max(8.0);
        self.nodes[m].style.abs = Some(Abs { h: Align::Start, v: Align::Start, x, y, x2: 0.0, y2: 0.0 });
        self.nodes[m].rect = Rect::new(x, y, mw, mh);
        self.make_layer(m, 32.0);
        let mo = self.theme.motion.clone();
        let origin = (if right { 0.0 } else { mw }, (row_y - y + self.theme.item_h / 2.0).clamp(0.0, mh));
        let l = self.layer(m);
        l.origin = origin;
        l.opacity.set(0.0);
        l.opacity.to_comp(1.0, mo.ms(mo.fast), Curve::Out3);
        if mo.moves() {
            let (ms, cv) = mo.open_curve(mo.normal);
            l.scale.set(1.0 - 0.05 * mo.distance.clamp(0.3, 1.5));
            l.scale.to_comp(1.0, ms, cv);
            l.dx.set(mo.travel(if right { -6.0 } else { 6.0 }));
            l.dx.to_comp(0.0, ms, cv);
        }
        self.sub_menu = Some(m);
        self.sub_of = i;
        if from_keyboard {
            self.menu_move(m, 1);
        }
        self.touch(main);
        self.a11y_dirty = true;
    }

    /// Closes the side menu (the main menu stays).
    pub fn close_sub(&mut self) {
        self.sub_open_at = None;
        self.sub_grace = None;
        let Some(m) = self.sub_menu.take() else { return };
        if self.menu_tip_at.is_some_and(|(id, _)| id == m) {
            self.forget_menu_tip(); // (its node may come back as another side menu)
        }
        if !self.alive(m) {
            return;
        }
        let mo = self.theme.motion.clone();
        let l = self.layer(m);
        l.closing = true;
        l.opacity.to_comp(0.0, mo.ms(mo.fast), Curve::Out3);
        if self.hot.map(|h| self.is_inside(h, m)).unwrap_or(false) {
            self.hot = None;
        }
        if let Some(main) = self.open_menu {
            self.touch(main);
        }
        self.a11y_dirty = true;
    }

    /// A menu row's tip goes (the menu closed or scrolled, the pointer left): the next row rested on shows its own.
    fn forget_menu_tip(&mut self) {
        if self.menu_tip_at.take().is_some() {
            self.tip_wait = None;
            self.hide_tip();
        }
    }

    pub fn close_menu(&mut self) {
        self.close_sub();
        self.forget_menu_tip();
        let Some(m) = self.open_menu.take() else { return };
        let owner = if let Kind::Menu { owner, .. } = self.nodes[m].kind { owner } else { 0 };
        let mo = self.theme.motion.clone();
        let l = self.layer(m);
        l.closing = true;
        l.opacity.to_comp(0.0, mo.ms(mo.fast), Curve::Out3);
        if mo.moves() {
            l.scale.to_comp(0.97, mo.fast, Curve::Out3);
        }
        self.events.push(Ev::MenuClosed(owner));
        if self.focus.map(|f| self.is_inside(f, m)).unwrap_or(false) || self.focus.is_none() {
            self.set_focus(Some(owner));
        }
        if self.hot.map(|h| self.is_inside(h, m)).unwrap_or(false) {
            self.hot = None;
        }
        self.a11y_dirty = true;
    }

    fn menu_move(&mut self, m: Id, d: i32) {
        self.light(m, None);
        let ms = self.theme.motion.ms(self.theme.motion.fast);
        let r = self.nodes[m].rect;
        if let Kind::Menu { items, hot, hot_y, .. } = &mut self.nodes[m].kind {
            let usable: Vec<usize> = (0..items.len()).filter(|&i| items[i].enabled && matches!(items[i].kind, ItemKind::Item | ItemKind::Check(_) | ItemKind::Sub(_) | ItemKind::Pair(_))).collect();
            if usable.is_empty() {
                return;
            }
            let pos = hot.and_then(|h| usable.iter().position(|&u| u == h));
            let n = match pos {
                // Home / End (a big step) go to the ends also when nothing is highlighted yet
                _ if d <= -100 => 0,
                _ if d >= 100 => usable.len() - 1,
                None => if d > 0 { 0 } else { usable.len() - 1 },
                Some(p) => (p as i32 + d).clamp(0, usable.len() as i32 - 1) as usize,
            };
            let i = usable[n];
            let y = r.y + self.theme.menu_pad + items[..i].iter().map(|it| it.height(self.theme.item_h)).sum::<f32>();
            if hot.is_none() { hot_y.set(y) } else { hot_y.to(y, ms, Curve::Out3) }
            *hot = Some(i);
        }
        self.changed(m);
        self.menu_reveal(m, true);
    }

    fn menu_pick(&mut self) {
        let Some(m) = self.open_menu else { return };
        if let Kind::Menu { hot: Some(h), .. } = self.nodes[m].kind {
            self.menu_choose(m, h);
        }
    }

    /// Picks item `i` of menu `m` (mouse, keys or screen reader). A drop-down's menu sets the drop-down instead.
    pub fn menu_choose(&mut self, m: Id, i: usize) {
        let pick = self.menu_pair_pick.take();
        let Kind::Menu { owner, .. } = self.nodes[m].kind else { return };
        let drop = matches!(self.nodes[owner].kind, Kind::Dropdown { .. });
        let Kind::Menu { items, owner, .. } = &mut self.nodes[m].kind else { return };
        let Some(it) = items.get_mut(i) else { return };
        if !it.enabled {
            return;
        }
        if matches!(it.kind, ItemKind::Sub(_)) {
            // a side-menu row: it opens (and stays open) instead of picking anything
            if self.open_menu == Some(m) {
                let kb = self.focus_visible;
                self.open_sub(i, kb);
            }
            return;
        }
        if let ItemKind::Check(c) = &mut it.kind {
            if !drop {
                *c = !*c;
            }
        }
        let id = match &it.kind {
            ItemKind::Pair(ch) => pick.filter(|p| ch.iter().any(|c| c.0 == *p)).unwrap_or(it.id),
            _ => it.id,
        };
        let (owner, stay) = (*owner, it.stay);
        self.touch(m);
        if stay {
            self.events.push(Ev::Menu(owner, id));
            return;
        }
        self.close_menu();
        if let Kind::Dropdown { sel, .. } = &mut self.nodes[owner].kind {
            if *sel != id as usize {
                *sel = id as usize;
                self.events.push(Ev::Select(owner, id as usize));
                self.layout_dirty = true;
                self.changed(owner);
            }
        } else {
            self.events.push(Ev::Menu(owner, id));
        }
    }

    /// A short message that rises in at the bottom and leaves the same way.
    /// A short message at the top, under the top bar (like 1.x: clear of the video bar and its popups).
    pub fn toast(&mut self, text: &str, icon: char) {
        if self.no_toasts {
            return;
        }
        // a new message replaces the one showing (they never stack)
        let now = anim::now();
        for t in self.toasts.iter_mut() {
            t.1 = t.1.min(now);
        }
        let ov = self.overlay;
        let place = if self.toasts_low { (Align::End, 28.0) } else { (Align::Start, self.menu_top + 6.0) };
        let t = self.add(ov, Kind::Toast { text: text.into(), icon }, Style::leaf().abs(Align::Center, place.0, 0.0, place.1));
        let rise = if self.toasts_low { 1.0 } else { -1.0 };
        self.nodes[t].name = text.into();
        self.make_layer(t, 32.0);
        let mo = self.theme.motion.clone();
        let l = self.layer(t);
        l.opacity.set(0.0);
        l.opacity.to_comp(1.0, mo.ms(mo.normal), Curve::Out3);
        if mo.moves() {
            let (ms, cv) = mo.open_curve(mo.slow);
            l.dy.set(rise * mo.travel(12.0));
            l.dy.to_comp(0.0, ms, cv);
        }
        self.toasts.push((t, anim::now() + 3.0));
        self.a11y_dirty = true;
    }

    /// A message that carries on from the one showing (skips that add up): its words change in place, it doesn't come
    /// in anew. Without one with this sign it is a new message.
    pub fn toast_go_on(&mut self, text: &str, icon: char) {
        let now = anim::now();
        let last = self.toasts.last().copied().filter(|&(t, at)| at > now && self.alive(t) && matches!(&self.nodes[t].kind, Kind::Toast { icon: i, .. } if *i == icon));
        let Some((t, _)) = last.filter(|_| !self.no_toasts) else { return self.toast(text, icon) };
        if let Kind::Toast { text: s, .. } = &mut self.nodes[t].kind {
            *s = text.into();
        }
        self.nodes[t].name = text.into();
        if let Some(l) = self.toasts.last_mut() {
            l.1 = now + 3.0;
        }
        self.changed(t);
        self.layout_dirty = true;
    }

    /// Lets go of what the mouse holds without the release (Esc during a drag on the time bar).
    pub fn let_go(&mut self) {
        let Some(id) = self.captured.take().filter(|&i| self.alive(i)) else { return };
        let ms = self.theme.motion.ms(self.theme.motion.fast);
        self.nodes[id].press.to(0.0, ms, Curve::Out3);
        if let Kind::Slider { drag, thumb, .. } = &mut self.nodes[id].kind {
            *drag = false;
            thumb.to(0.0, ms, Curve::Out3);
        }
        self.touch(id);
    }

    /// Tests: the text of the tooltip on screen.
    /// (tests) The middle of the row with this label in the open menu / the open side menu (window coordinates).
    pub fn t_menu_row(&self, label: &str) -> Option<(f32, f32)> {
        self.t_row_in(self.open_menu?, label)
    }
    pub fn t_sub_row(&self, label: &str) -> Option<(f32, f32)> {
        self.t_row_in(self.sub_menu?, label)
    }
    fn t_row_in(&self, m: Id, label: &str) -> Option<(f32, f32)> {
        let r = self.nodes[m].rect;
        if let Kind::Menu { items, scroll, .. } = &self.nodes[m].kind {
            let mut y = r.y + self.theme.menu_pad - scroll.offset.peek();
            for it in items {
                let h = it.height(self.theme.item_h);
                if it.label == label {
                    return Some((r.cx(), y + h / 2.0));
                }
                y += h;
            }
        }
        None
    }
    /// (tests) Where the messages on screen are.
    pub fn t_toast_rects(&self) -> Vec<Rect> {
        self.toasts.iter().filter(|(id, _)| self.alive(*id) && self.nodes[*id].shown).map(|(id, _)| self.nodes[*id].rect).collect()
    }
    /// (tests) The message on screen now.
    pub fn t_toast_text(&self) -> Option<String> {
        self.toasts.iter().rev().find_map(|(id, _)| match &self.nodes[*id].kind {
            Kind::Toast { text, .. } => Some(text.clone()),
            _ => None,
        })
    }
    /// Is everything that opens (menus, tooltips, dialogs) above the rest? Then the overlay is the root's last child.
    pub fn t_overlay_on_top(&self) -> bool {
        self.nodes[self.root].children.last() == Some(&self.overlay)
    }
    pub fn t_show_tip(&mut self, id: Id) {
        self.show_tip(id);
    }
    pub fn t_tip_text(&self) -> Option<String> {
        self.tip_node.filter(|&t| self.alive(t)).and_then(|t| if let Kind::Tooltip { text } = &self.nodes[t].kind { Some(text.clone()) } else { None })
    }
    fn hide_tip(&mut self) {
        self.tip_wait = None;
        if let Some(t) = self.tip_node.take() {
            self.tip_off = anim::now();
            if self.alive(t) {
                let ms = self.theme.motion.ms(self.theme.motion.fast * 0.6);
                let l = self.layer(t);
                l.closing = true;
                l.opacity.to_comp(0.0, ms, Curve::Out3);
            }
        }
    }

    fn show_tip(&mut self, owner: Id) {
        let text = self.nodes[owner].tip.clone();
        let ov = self.overlay;
        let t = self.add(ov, Kind::Tooltip { text }, Style::leaf().abs(Align::Start, Align::Start, 0.0, 0.0));
        let (tw, th) = self.measure(t, self.w, self.h);
        let o = self.nodes[owner].rect;
        let (ody, odx) = self.layer_offset(owner);
        let o = o.offset(odx, ody);
        let x = (o.cx() - tw / 2.0).clamp(4.0, (self.w - tw - 4.0).max(4.0));
        let below = o.b() + 6.0 + th < self.h - 4.0;
        let y = if below { o.b() + 6.0 } else { o.y - 6.0 - th };
        // a row of an icon-only rail: to the right of the row, centred on it
        let (x, y) = match self.tip_row.take() {
            // (left of the row when the right has no room: a menu at the window's right edge)
            Some(rr) if rr.r() + 18.0 + odx + tw > self.w - 4.0 && rr.x - 18.0 - tw + odx >= 4.0 => (rr.x - 18.0 - tw + odx, rr.cy() + ody - th / 2.0),
            Some(rr) => (rr.r() + 18.0 + odx, rr.cy() + ody - th / 2.0),
            None => (x, y),
        };
        self.nodes[t].style.abs = Some(Abs { h: Align::Start, v: Align::Start, x, y, x2: 0.0, y2: 0.0 });
        self.make_layer(t, 16.0);
        let ms = self.theme.motion.ms(self.theme.motion.fast);
        let l = self.layer(t);
        l.opacity.set(0.0);
        l.opacity.to_comp(1.0, ms, Curve::Out3);
        self.tip_node = Some(t);
    }

    /// Timers: tooltips, toasts, caret blink. Called on every wake-up.
    pub fn timers(&mut self) {
        let now = anim::now();
        if let Some((o, at)) = self.tip_wait {
            if now >= at - 0.002 {
                self.tip_wait = None;
                if self.alive(o) && self.hot == Some(o) && self.mouse_in {
                    self.show_tip(o);
                }
            }
        }
        // a side menu opens when the pointer has rested on its row; rows held deaf on the way to it hear again
        if let Some((i, at)) = self.sub_open_at {
            if now >= at - 0.002 {
                self.sub_open_at = None;
                let still = self.open_menu.map(|m| matches!(&self.nodes[m].kind, Kind::Menu { hot: Some(h), .. } if *h == i)).unwrap_or(false);
                if still {
                    self.open_sub(i, false);
                }
            }
        }
        if let Some(at) = self.sub_grace {
            if now >= at - 0.002 {
                self.sub_grace = None;
                let (mx, my) = self.mouse;
                let over_main = self.open_menu.is_some() && self.hit(mx, my) == self.open_menu;
                if over_main {
                    // still on another row: it takes over (the wedge is measured from here now)
                    self.prev_mouse = (mx + 1000.0, my);
                    if let Some(m) = self.open_menu {
                        self.hover_inside(m, mx, my);
                    }
                }
            }
        }
        let mo = self.theme.motion.clone();
        let mut i = 0;
        while i < self.toasts.len() {
            let (t, at) = self.toasts[i];
            if now >= at - 0.002 {
                self.toasts.remove(i);
                if self.alive(t) {
                    let away = if self.toasts_low { 12.0 } else { -12.0 };
                    let l = self.layer(t);
                    l.closing = true;
                    l.opacity.to_comp(0.0, mo.ms(mo.normal), Curve::Out3);
                    if mo.moves() {
                        l.dy.to_comp(away, mo.normal, Curve::Out3);
                    }
                }
            } else {
                i += 1;
            }
        }
        if let Some(f) = self.focus {
            if matches!(self.nodes[f].kind, Kind::TextBox(_)) {
                self.touch(f);
            }
        }
    }

    pub fn next_timer(&self) -> f64 {
        let mut t = f64::INFINITY;
        if let Some((_, at)) = self.tip_wait {
            t = t.min(at);
        }
        for (_, at) in &self.toasts {
            t = t.min(*at);
        }
        if let Some((_, at)) = self.sub_open_at {
            t = t.min(at);
        }
        if let Some(at) = self.sub_grace {
            t = t.min(at);
        }
        if let Some(f) = self.focus {
            if let Kind::TextBox(tb) = &self.nodes[f].kind {
                let b = self.caret_blink;
                let el = anim::now() - tb.last_edit;
                // blink for 5 s after the last edit, then stay on (as Windows does with its default)
                if el < 5.0 {
                    t = t.min(tb.last_edit + ((el / b).floor() + 1.0) * b);
                }
            }
        }
        t
    }

    // ---------------------------------------------------------------- frames

    /// Builds the next frame: lays out if needed, redraws only dirty surfaces, sends layer properties.
    /// Returns (frame, keep ticking?).
    pub fn build_frame(&mut self, done: Option<Arc<Done>>) -> (Option<Frame>, bool) {
        if self.layout_dirty {
            self.layout();
        }
        // the video's picture came (or went): the glass over it turns live (or back to the poster's blurred copy)
        let live = crate::gfx::LIVE_GLASS.load(std::sync::atomic::Ordering::Relaxed) && self.video_live.as_ref().map(|v| v.is_shown()).unwrap_or(false);
        if live != self.glass_live {
            if let Some(g) = self.glass.as_mut() {
                g.0 = if live { crate::gfx::VIDEO_GLASS } else { self.glass_still };
                self.glass_live = live;
                for n in self.nodes.iter_mut() {
                    if let Some(l) = n.layer.as_mut() {
                        l.dirty = true;
                    }
                }
            }
        }
        let mut active = false;
        let pw = (self.w * self.scale).round() as u32;
        let ph = (self.h * self.scale).round() as u32;
        let mut base = None;
        let shot = self.shot.take();
        if shot.is_some() {
            self.base_dirty = true;
            for n in self.nodes.iter_mut() {
                if let Some(l) = n.layer.as_mut() {
                    l.dirty = true;
                }
            }
        }
        if self.base_dirty {
            self.base_dirty = false;
            self.draws.0 += 1;
            self.paint_active = None;
            self.paint_clip = None;
            let mut out = Vec::with_capacity(256);
            crate::paint::paint_tree(self, self.root, &mut out, None);
            if self.paint_active.take().is_some() {
                self.base_dirty = true;
                active = true;
            }
            base = Some(out);
        }
        // The video's dim (Fill::Scrim) lies over the picture's own box, drawn in a layer of its own: when the box
        // moves (the glide back after trimming or cropping, a zoom, a turn) that layer is drawn again. (Agent users
        // round, 19 Dec 2026: after Trim or Crop the dim stayed at the trim's smaller box until the next file, a
        // "ghost rectangle" over the video. `--scrim-old` = before.)
        let place = self.image_place.map(|(d, a, ..)| (d.x, d.y, d.w, d.h, a));
        if place != self.scrim_for && !crate::util::flag("--scrim-old") {
            self.scrim_for = place;
            for n in self.nodes.iter_mut() {
                if n.alive && matches!(n.kind, Kind::Panel { fill: Fill::Scrim, .. }) {
                    if let Some(l) = n.layer.as_mut() {
                        l.dirty = true;
                    }
                }
            }
        }
        // layers, bottom to top in tree order
        let mut ids = Vec::new();
        self.collect_layers(self.root, &mut ids);
        // open menus cover the UI under them (also see-through Clear ones: only the picture / video shows there):
        // every layer outside the overlay is drawn with the menus' shapes cut out; when they change, all again
        let rm = self.theme.r_menu;
        let hole_of: Vec<(Id, Rect, f32)> = ids
            .iter()
            .filter(|&&i| !self.nodes[i].layer.as_ref().map(|l| l.closing).unwrap_or(false))
            .filter_map(|&i| if matches!(self.nodes[i].kind, Kind::Menu { .. }) { Some((i, self.nodes[i].rect, rm)) } else if self.nodes[i].hole > 0.0 { Some((i, self.nodes[i].rect, self.nodes[i].hole)) } else { None })
            .collect();
        let holes: Vec<(Rect, f32)> = hole_of.iter().map(|h| (h.1, h.2)).collect();
        if holes != self.holes_sent {
            self.holes_sent = holes.clone();
            for &i in &ids {
                if !self.in_overlay(i) {
                    if let Some(l) = self.nodes[i].layer.as_mut() {
                        l.dirty = true;
                    }
                }
            }
        }
        let mut layers = Vec::with_capacity(ids.len());
        let mut remove = Vec::new();
        let fno = self.frame_no as u32;
        for id in ids {
            let s = self.scale;
            let r = self.nodes[id].rect;
            let l = self.nodes[id].layer.as_ref().unwrap();
            if l.closing && l.opacity.done() {
                remove.push(id);
                continue;
            }
            let m = l.margin;
            let x0 = ((r.x - m) * s).floor() as i32;
            let y0 = ((r.y - m) * s).floor() as i32;
            let x1 = ((r.r() + m) * s).ceil() as i32;
            let y1 = ((r.b() + m) * s).ceil() as i32;
            let px = (x0, y0, (x1 - x0).max(1) as u32, (y1 - y0).max(1) as u32);
            // the part to redraw, in whole physical pixels inside the layer (None = all of it)
            // a layer faded out completely isn't redrawn (nothing to see); it is redrawn whole when it shows again
            let hidden = shot.is_none() && !l.closing && l.opacity.target() == 0.0 && l.opacity.done();
            let full = !hidden && (l.dirty || l.sent_px != px);
            let update = if full || hidden {
                None
            } else {
                l.dirty_rect.map(|d| {
                    let ux0 = ((d.x * s).floor() as i32).max(x0);
                    let uy0 = ((d.y * s).floor() as i32).max(y0);
                    let ux1 = ((d.r() * s).ceil() as i32).min(x1);
                    let uy1 = ((d.b() * s).ceil() as i32).min(y1);
                    (ux0, uy0, (ux1 - ux0).max(0) as u32, (uy1 - uy0).max(0) as u32)
                })
            };
            let empty = matches!(update, Some((_, _, w, h)) if w == 0 || h == 0);
            let content = if full || (update.is_some() && !empty) {
                self.paint_clip = update.map(|u| Rect::new(u.0 as f32 / s, u.1 as f32 / s, u.2 as f32 / s, u.3 as f32 / s));
                self.paint_active = None;
                let mut out = Vec::with_capacity(64);
                let lb = Rect::new(x0 as f32 / s, y0 as f32 / s, (x1 - x0) as f32 / s, (y1 - y0) as f32 / s);
                let cut: Vec<(Rect, f32)> = if Some(id) == self.open_menu {
                    // a side menu that has to overlap its main menu (a narrow window) covers it: nothing of the main
                    // menu shows through a see-through side menu
                    self.sub_menu.filter(|&s| self.nodes[s].alive && !self.nodes[s].layer.as_ref().map(|l| l.closing).unwrap_or(false)).map(|s| self.nodes[s].rect).filter(|h| h.intersect(&lb).w > 0.0 && h.intersect(&lb).h > 0.0).map(|h| vec![(h, self.theme.r_menu)]).unwrap_or_default()
                } else if self.in_overlay(id) {
                    Vec::new()
                } else {
                    // (a covering layer is not cut out of itself, nor out of what is inside it)
                    hole_of.iter().filter(|(o, h, _)| !self.is_within(id, *o) && h.intersect(&lb).w > 0.0 && h.intersect(&lb).h > 0.0).map(|(_, h, r)| (*h, *r)).collect()
                };
                // (one mask per hole: in one mask, two holes that overlap, a side menu over its main menu, would
                // leave their shared part uncut: the mask's fill is odd-even)
                for h in &cut {
                    out.push(crate::gfx::Cmd::Holes { bounds: lb, holes: vec![*h] });
                }
                crate::paint::paint_tree(self, id, &mut out, Some(id));
                for _ in &cut {
                    out.push(crate::gfx::Cmd::Unopacity);
                }
                self.paint_clip = None;
                let still = self.paint_active.take();
                let l = self.nodes[id].layer.as_mut().unwrap();
                l.dirty = false;
                // nodes still animating are redrawn next frame (only their part)
                l.dirty_rect = still;
                active |= still.is_some();
                if update.is_some() {
                    self.partial_draws += 1;
                    self.draws.2 += 1;
                } else {
                    self.draws.1 += 1;
                    if self.draws_whole.len() < 400 {
                        let n = self.nodes[id].name.clone();
                        self.draws_whole.push(n);
                    }
                }
                Some(out)
            } else {
                let l = self.nodes[id].layer.as_mut().unwrap();
                if hidden && (l.dirty_rect.is_some() || l.sent_px != px) {
                    l.dirty = true;
                }
                l.dirty_rect = None;
                None
            };
            let l = self.nodes[id].layer.as_mut().unwrap();
            let update = if content.is_some() { update } else { None };
            l.sent_px = px;
            let mut props: [Prop; 4] = Default::default();
            for (k, a) in [&mut l.opacity, &mut l.dx, &mut l.dy, &mut l.scale].into_iter().enumerate() {
                let fresh = a.ver != l.sent_gen[k];
                if fresh && a.is_comp() {
                    a.restart_now();
                }
                l.sent_gen[k] = a.ver;
                let running = !a.done();
                props[k] = if a.is_comp() && running {
                    anim::wake_at(a.end_time());
                    let (end, segs, dur) = a.comp_map(0.0, 1.0, f32::MIN, f32::MAX);
                    Prop { ver: a.ver, value: end, anim: Some((segs, dur, end)) }
                } else if running {
                    active = true;
                    Prop { ver: fno | 0x8000_0000, value: a.get(), anim: None }
                } else {
                    Prop { ver: a.ver, value: a.peek(), anim: None }
                };
            }
            let [opacity, dx, dy, scale] = props;
            let origin = ((l.origin.0 + m) * s, (l.origin.1 + m) * s);
            layers.push(LayerMsg { id: l.id, px, content, update, earlier: Vec::new(), opacity, dx, dy, scale, origin });
        }
        let hovers = self.hover_msgs(fno, &mut active);
        self.hovers_dirty = false;
        for id in remove {
            self.remove(id);
            self.a11y_dirty = true;
        }
        self.text.end_frame();
        self.frame_no += 1;
        let wake = anim::take_wake().min(self.next_timer());
        self.wake = wake;
        let video = self.video_cmd();
        let video_blur = if (self.video_blur - self.video_blur_sent).abs() > 0.001 {
            self.video_blur_sent = self.video_blur;
            Some(self.video_blur)
        } else {
            None
        };
        let hold = std::mem::take(&mut self.hold_next);
        (Some(Frame { w: pw, h: ph, origin: self.origin_px, boxed: self.view_px.is_some(), scale: self.scale, base, layers, hovers, done, shot, video, video_blur, hold, round: self.window_round, cover: self.cover_next.take() }), active)
    }

    /// The video for this frame: shown where the stage's picture is drawn (sent only when it changed).
    fn video_cmd(&mut self) -> crate::gfx::VideoCmd {
        use crate::gfx::VideoCmd;
        let Some(sh) = self.video_live.clone() else {
            return if self.video_sent.take().is_some() { VideoCmd::Hide } else { VideoCmd::Keep };
        };
        let Some((dst, ang, target, stage)) = self.image_place else {
            return if self.video_sent.take().is_some() { VideoCmd::Hide } else { VideoCmd::Keep };
        };
        let win = Rect::new(0.0, 0.0, self.w, self.h);
        match crate::player::place_for(dst, ang, target, stage.intersect(&win), self.scale) {
            Some(p) => {
                if self.video_sent.as_ref().map(|s| s.0 == sh.id && s.1 == p && s.2).unwrap_or(false) {
                    return VideoCmd::Keep;
                }
                self.video_sent = Some((sh.id, p, sh.is_shown()));
                VideoCmd::Show(sh, p)
            }
            None => {
                if self.video_sent.take().is_some() { VideoCmd::Hide } else { VideoCmd::Keep }
            }
        }
    }

    /// In the overlay (menus, toasts, tooltips: drawn over everything, never cut by a menu).
    /// Is `id` the node `anc` or inside it?
    pub fn within(&self, id: Id, anc: Id) -> bool {
        self.is_within(id, anc)
    }
    fn is_within(&self, id: Id, anc: Id) -> bool {
        let mut cur = Some(id);
        while let Some(c) = cur {
            if c == anc {
                return true;
            }
            cur = self.nodes[c].parent;
        }
        false
    }

    fn in_overlay(&self, id: Id) -> bool {
        let mut cur = Some(id);
        while let Some(c) = cur {
            if c == self.overlay {
                return true;
            }
            cur = self.nodes[c].parent;
        }
        false
    }

    fn collect_layers(&self, id: Id, out: &mut Vec<Id>) {
        let n = &self.nodes[id];
        if !n.shown || !n.alive {
            return;
        }
        if n.layer.is_some() {
            out.push(id);
        }
        for &c in &n.children {
            self.collect_layers(c, out);
        }
    }

    /// True if any surface needs drawing (nothing to do = no frame at all).
    pub fn needs_frame(&self) -> bool {
        // compositor-run anims need no frames while they play (only one to start them, and one to remove a closed layer)
        let app_run = |a: &Anim| !a.is_comp() && !a.done();
        self.shot.is_some()
            || self.hovers_dirty
            || self.hovers.iter().any(|h| h.op.ver != h.sent || (!h.op.is_comp() && !h.op.done()))
            || self.layout_dirty
            || self.base_dirty
            || self.nodes.iter().any(|n| {
                n.alive
                    && n.shown
                    && n.layer
                        .as_ref()
                        .map(|l| {
                            ((l.dirty || l.dirty_rect.is_some()) && !(!l.closing && l.opacity.target() == 0.0 && l.opacity.done()))
                                || (l.closing && l.opacity.done())
                                || l.sent_gen != [l.opacity.ver, l.dx.ver, l.dy.ver, l.scale.ver]
                                || app_run(&l.opacity)
                                || app_run(&l.dx)
                                || app_run(&l.dy)
                                || app_run(&l.scale)
                        })
                        .unwrap_or(false)
            })
    }
}

pub const LIST_ROW: f32 = 36.0;

/// Is the pointer, going from (px, py) to (x, y), heading for the side menu `sr`? True inside the wedge from where it
/// was to the side menu's two near corners (12 DIPs of slack), and not moving away from it.
fn aims_at(px: f32, py: f32, x: f32, y: f32, sr: Rect) -> bool {
    let right = sr.cx() > px;
    let (ex, moved) = if right { (sr.x, x - px) } else { (sr.r(), px - x) };
    if moved < 0.5 {
        return false;
    }
    let (a, b, c) = ((px, py), (ex, sr.y - 12.0), (ex, sr.b() + 12.0));
    let sign = |p: (f32, f32), q: (f32, f32), r: (f32, f32)| (p.0 - r.0) * (q.1 - r.1) - (q.0 - r.0) * (p.1 - r.1);
    let p = (x, y);
    let (d1, d2, d3) = (sign(p, a, b), sign(p, b, c), sign(p, c, a));
    let neg = d1 < 0.0 || d2 < 0.0 || d3 < 0.0;
    let pos = d1 > 0.0 || d2 > 0.0 || d3 > 0.0;
    !(neg && pos)
}

/// The enabled menu item at y (index, its top), or None over a divider, heading or the padding.
fn menu_item_at(items: &[MenuItem], top: f32, item_h: f32, y: f32) -> Option<(usize, f32)> {
    let mut yy = top;
    for (i, it) in items.iter().enumerate() {
        let h = it.height(item_h);
        if y >= yy && y < yy + h {
            return if it.enabled { Some((i, yy)) } else { None };
        }
        yy += h;
    }
    None
}

/// A rail narrower than this shows only its icons (Settings at medium widths); each row's name is its tooltip.
pub const ICON_RAIL: f32 = 80.0;

pub fn role_style(t: &Theme, r: TextRole) -> crate::text::TextStyle {
    match r {
        TextRole::Body | TextRole::Secondary => t.body,
        TextRole::Heading => {
            let mut s = t.caption;
            if t.heading_caps > 0.0 {
                s.size = 11.0;
                s.spacing = t.heading_caps;
            } else {
                s.weight = 600;
            }
            s
        }
        TextRole::HeadingIcon => t.icon_small,
        TextRole::RowIcon => t.icon,
        TextRole::BigIcon => crate::text::TextStyle { size: 30.0, ..t.icon },
        TextRole::Strong => t.body_strong,
        TextRole::Caption | TextRole::Caption2 => t.caption,
        TextRole::Subtitle => t.subtitle,
        TextRole::Title => t.title,
        TextRole::Stat => crate::text::TextStyle { size: t.title.size.min(26.0), tnum: true, spacing: -0.3, ..t.title },
        TextRole::OnPicture => crate::text::TextStyle { size: 15.0, weight: 600, ..t.body },
        TextRole::OnPicture2 => crate::text::TextStyle { size: 13.0, weight: 400, ..t.body },
        TextRole::Display => crate::text::TextStyle { size: 60.0, weight: 400, tnum: true, spacing: -2.5, ..t.body },
        TextRole::DisplaySmall => crate::text::TextStyle { size: 28.0, weight: 400, tnum: true, spacing: -0.8, ..t.body },
        TextRole::Display2 => crate::text::TextStyle { size: 22.0, weight: 400, tnum: true, ..t.body },
        TextRole::Display2Small => crate::text::TextStyle { size: 15.0, weight: 400, tnum: true, ..t.body },
    }
}

fn snap(r: Rect) -> Rect {
    // whole DIPs keep 1 px lines sharp at 100%; fractional scales are handled by the renderer
    let x = r.x.round();
    let y = r.y.round();
    Rect::new(x, y, (r.r().round() - x).max(0.0), (r.b().round() - y).max(0.0))
}

/// The scroll bar thumb of a scroll view or list.
pub fn scroll_thumb(r: Rect, s: &Scroller) -> Option<Rect> {
    if s.max <= 0.5 {
        return None;
    }
    let content = r.h + s.max;
    let th = (r.h * r.h / content).max(24.0);
    let y = r.y + (r.h - th) * (s.offset.peek() / s.max).clamp(0.0, 1.0);
    Some(Rect::new(r.r() - 8.0, y, 6.0, th))
}

/// "Ctrl+Shift+K" style name of a key combination (English names, as 1.x shows them).
pub fn key_combo(vk: u16, shift: bool, ctrl: bool, alt: bool) -> String {
    let mut s = String::new();
    if ctrl {
        s.push_str("Ctrl+");
    }
    if alt {
        s.push_str("Alt+");
    }
    if shift {
        s.push_str("Shift+");
    }
    s.push_str(&key_name(vk));
    s
}

pub fn key_name(vk: u16) -> String {
    let named = match vk {
        0x08 => "Backspace",
        0x09 => "Tab",
        0x0D => "Enter",
        0x13 => fvlang::t("key.pause"),
        0x1B => "Esc",
        0x20 => fvlang::t("key.space"),
        0x21 => "Page Up",
        0x22 => "Page Down",
        0x23 => "End",
        0x24 => "Home",
        0x25 => fvlang::t("key.left"),
        0x26 => fvlang::t("key.up"),
        0x27 => fvlang::t("key.right"),
        0x28 => fvlang::t("key.down"),
        0x2C => "Print Screen",
        0x2D => "Insert",
        0x2E => fvlang::t("key.delete"),
        0x5D => fvlang::t("key.menu"),
        0x6A => "Num *",
        0x6B => "Num +",
        0x6D => "Num -",
        0x6E => "Num .",
        0x6F => "Num /",
        0xA6 => fvlang::t("key.browserBack"),
        0xA7 => fvlang::t("key.browserForward"),
        0xAD => fvlang::t("key.mute"),
        0xAE => fvlang::t("key.volumeDown"),
        0xAF => fvlang::t("key.volumeUp"),
        0xB0 => fvlang::t("key.nextTrack"),
        0xB1 => fvlang::t("key.prevTrack"),
        0xB3 => "Play/Pause",
        _ => "",
    };
    if !named.is_empty() {
        return named.into();
    }
    match vk {
        0x30..=0x39 | 0x41..=0x5A => (vk as u8 as char).to_string(),
        0x60..=0x69 => format!("Num {}", vk - 0x60),
        0x70..=0x87 => format!("F{}", vk - 0x6F),
        _ => {
            let c = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::MapVirtualKeyW(vk as u32, windows::Win32::UI::Input::KeyboardAndMouse::MAPVK_VK_TO_CHAR) } & 0xFFFF;
            match char::from_u32(c) {
                Some(ch) if c > 32 => ch.to_uppercase().to_string(),
                _ => fvlang::tf("key.other", &[("vk", &vk.to_string())]),
            }
        }
    }
}

impl Ui {
    /// Scrolls a tall menu so its highlighted item is in view (keyboard moves, a drop-down's chosen option).
    fn menu_reveal(&mut self, m: Id, glide: bool) {
        let r = self.nodes[m].rect;
        let (pad, ih) = (self.theme.menu_pad, self.theme.item_h);
        let ms = if glide { self.theme.motion.ms(self.theme.motion.fast) } else { 0.0 };
        if let Kind::Menu { hot_y, scroll, .. } = &mut self.nodes[m].kind {
            if scroll.max <= 0.0 {
                return;
            }
            let y = hot_y.target() - r.y; // item top inside the content
            let off = scroll.offset.target();
            if y - pad < off {
                scroll.to(y - pad, ms);
            } else if y + ih + pad > off + r.h {
                scroll.to(y + ih + pad - r.h, ms);
            }
        }
        self.touch(m);
    }
}

/// A menu taller than the window: how much of the "more above / more below" arrow shows (`--menu-more-old`: none).
pub fn menu_more(offset: f32, max: f32) -> (f32, f32) {
    if max <= 0.5 || crate::util::flag("--menu-more-old") {
        return (0.0, 0.0);
    }
    ((offset / 12.0).clamp(0.0, 1.0), ((max - offset) / 12.0).clamp(0.0, 1.0))
}

// ---------------------------------------------------------------- the boundary sweep's checker (tests only)

fn lint_kind(k: &Kind) -> &'static str {
    match k {
        Kind::Panel { .. } => "panel",
        Kind::Label { .. } => "label",
        Kind::Button { .. } => "button",
        Kind::Slider { .. } => "slider",
        Kind::Switch { .. } => "switch",
        Kind::TextBox(_) => "textbox",
        Kind::Scroll(_) => "scroll",
        Kind::List { .. } => "list",
        Kind::Menu { .. } => "menu",
        Kind::Dropdown { .. } => "dropdown",
        Kind::Segmented { .. } => "segmented",
        Kind::KeyBox { .. } => "keybox",
        Kind::Progress { .. } => "progress",
        Kind::Toast { .. } => "toast",
        Kind::Tooltip { .. } => "tooltip",
        Kind::Peek { .. } => "peek",
        Kind::Image { .. } => "image",
        Kind::Swatch { .. } => "swatch",
        Kind::LookCard { .. } => "lookcard",
        Kind::ColorPad { .. } => "colorpad",
        Kind::Grid(_) => "grid",
        Kind::Subs { .. } => "subs",
        Kind::Rich(_) => "rich",
        Kind::Spacer => "spacer",
    }
}

impl Ui {
    /// Shown, with every part above it shown, and no layer on the way that is closing or faded out.
    fn lint_visible(&self, id: Id) -> bool {
        let mut cur = Some(id);
        while let Some(c) = cur {
            let n = &self.nodes[c];
            if !n.alive || !n.shown {
                return false;
            }
            if let Some(l) = &n.layer {
                if l.closing || l.opacity.target() < 0.05 {
                    return false;
                }
            }
            cur = n.parent;
        }
        true
    }

    /// "button 'Save clip' in 'trim bar'": the node's kind and name, and the nearest named part it sits in.
    fn lint_where(&self, id: Id) -> String {
        let n = &self.nodes[id];
        let mut s = format!("{} '{}'", lint_kind(&n.kind), n.name);
        let mut cur = n.parent;
        let mut k = 0;
        while let Some(c) = cur {
            if !self.nodes[c].name.is_empty() {
                s.push_str(&format!(" in '{}'", self.nodes[c].name));
                k += 1;
                if k == 2 {
                    break;
                }
            }
            cur = self.nodes[c].parent;
        }
        s
    }

    /// The part of the window a node's content can show in (the scroll areas above it), whether one of them scrolls
    /// it, and the node whose layer it is drawn on.
    fn lint_frame(&self, id: Id) -> (Rect, bool, Id) {
        let mut clip = Rect::new(0.0, 0.0, self.w, self.h);
        let mut scrolled = false;
        let mut layer = self.root;
        let mut got_layer = false;
        let mut cur = self.nodes[id].parent;
        if self.nodes[id].layer.is_some() {
            layer = id;
            got_layer = true;
        }
        while let Some(c) = cur {
            let n = &self.nodes[c];
            if matches!(n.kind, Kind::Scroll(_)) {
                clip = clip.intersect(&n.rect);
                scrolled = true;
            }
            if n.layer.is_some() && !got_layer {
                layer = c;
                got_layer = true;
            }
            cur = n.parent;
        }
        (clip, scrolled, layer)
    }

    /// Tests (the final release check's boundary sweep, 20 Dec 2026): everything on screen checked. One line per
    /// finding, "KIND | where | words | box":
    ///   CUT      a text that ends in "..." (its room is too small)
    ///   SPILL    a text that sticks out of its own control's box
    ///   OFF      a text that runs out of its scroll area sideways, or out of the window
    ///   OVERLAP  two texts, or two controls, lying over each other
    ///   OUTSIDE  a control (partly) outside the window or sideways out of its scroll area
    ///   EDGE     a control nearer to its bar's left or right edge than the bar's margin
    ///   SQUEEZED a control with almost no room left
    ///   COVERED  a control whose middle the pointer can't reach (something else lies over it)
    /// It draws every layer once into a throw-away list (nothing reaches the screen) and reads the layout.
    pub fn lint(&mut self) -> Vec<String> {
        if self.layout_dirty {
            self.layout();
        }
        let (clip0, act0) = (self.paint_clip.take(), self.paint_active.take());
        crate::paint::LINT_REC.with(|r| *r.borrow_mut() = Some(Vec::new()));
        crate::text::LINT_TEXTS.with(|r| *r.borrow_mut() = Some(std::collections::HashMap::new()));
        let mut out = Vec::new();
        crate::paint::paint_tree(self, self.root, &mut out, None);
        let layers: Vec<Id> = (0..self.nodes.len()).filter(|&i| i != self.root && self.nodes[i].alive && self.nodes[i].layer.is_some()).collect();
        for id in layers {
            if self.lint_visible(id) {
                out.clear();
                crate::paint::paint_tree(self, id, &mut out, Some(id));
            }
        }
        let recs = crate::paint::LINT_REC.with(|r| r.borrow_mut().take()).unwrap_or_default();
        let texts = crate::text::LINT_TEXTS.with(|r| r.borrow_mut().take()).unwrap_or_default();
        self.paint_clip = clip0;
        self.paint_active = act0;

        let mut found: Vec<String> = Vec::new();
        let is_icon = |s: &str| s.chars().all(|c| ('\u{E000}'..='\u{F8FF}').contains(&c));
        let fmt = |r: Rect| format!("{:.0},{:.0} {:.0}x{:.0}", r.x, r.y, r.w, r.h);
        // texts: (node, box in the window, words, layer, clip, scrolled)
        let mut seen = std::collections::HashSet::new();
        let mut boxes: Vec<(Id, Rect, String, Id, bool)> = Vec::new();
        self.lint_words.clear();
        for (id, x, y, w, h, trimmed, key) in recs {
            if !self.alive(id) || !self.lint_visible(id) || !seen.insert((id, key)) {
                continue;
            }
            let Some((s, cut)) = texts.get(&key) else { continue };
            let trimmed = trimmed || *cut;
            if s.trim().is_empty() {
                continue;
            }
            let (dy, dx) = self.layer_offset(id);
            let b = Rect::new(x + dx, y + dy, w, h);
            let (clip, scrolled, layer) = self.lint_frame(id);
            let icon = is_icon(s);
            let words: String = s.replace('\n', " / ").chars().take(70).collect();
            let wh = self.lint_where(id);
            let n = &self.nodes[id];
            let nr = Rect::new(n.rect.x + dx, n.rect.y + dy, n.rect.w, n.rect.h);
            if trimmed && !icon {
                found.push(format!("CUT | {wh} | {words} | {} in {}", fmt(b), fmt(nr)));
            }
            // inside its own control's box (kinds that draw their words inside themselves; lists and menus scroll
            // their own rows, so only sideways there)
            let own = matches!(n.kind, Kind::Label { .. } | Kind::Button { .. } | Kind::Switch { .. } | Kind::Dropdown { .. } | Kind::Segmented { .. } | Kind::KeyBox { .. } | Kind::Toast { .. } | Kind::Tooltip { .. } | Kind::Menu { .. } | Kind::List { .. });
            let own_scrolls = matches!(n.kind, Kind::Menu { .. } | Kind::List { .. } | Kind::Grid(_));
            if own && !icon && nr.w > 0.0 && nr.h > 0.0 {
                let side = b.x < nr.x - 2.0 || b.r() > nr.r() + 2.0;
                let updown = !own_scrolls && (b.y < nr.y - 2.0 || b.b() > nr.b() + 2.0);
                if side || updown {
                    found.push(format!("SPILL | {wh} | {words} | {} out of {}", fmt(b), fmt(nr)));
                }
            }
            if !icon {
                let side = b.x < clip.x - 1.5 || b.r() > clip.r() + 1.5;
                let updown = !scrolled && !own_scrolls && (b.y < -1.5 || b.b() > self.h + 1.5);
                if side || updown {
                    found.push(format!("OFF | {wh} | {words} | {} beyond {}", fmt(b), fmt(clip)));
                }
            }
            // (for "lying over each other": only what shows of it, a row scrolled under a header is not over it)
            let vis = b.intersect(&clip);
            if vis.w > 1.0 && vis.h > 1.0 {
                if !icon && !self.lint_words.contains(&words) {
                    self.lint_words.push(words.clone());
                }
                boxes.push((id, vis, words, layer, icon));
            }
        }
        // texts over each other on the same layer
        for i in 0..boxes.len() {
            for j in (i + 1)..boxes.len() {
                let (a, b) = (&boxes[i], &boxes[j]);
                // (an icon over words of its own control: a menu's "more below" arrow over its fading last row)
                if a.3 != b.3 || (a.4 && b.4) || ((a.4 || b.4) && a.0 == b.0) {
                    continue;
                }
                let x = a.1.intersect(&b.1);
                let need = if a.4 || b.4 { 6.0 } else { 3.0 };
                if x.w >= need && x.h >= need {
                    found.push(format!("OVERLAP | {} + {} | {} + {} | {} + {}", self.lint_where(a.0), self.lint_where(b.0), a.2, b.2, fmt(a.1), fmt(b.1)));
                }
            }
        }
        // menus, messages, tips, cards and panes (everything drawn on a layer of its own): inside the window
        for id in 0..self.nodes.len() {
            if id == self.root || !self.nodes[id].alive || !self.lint_visible(id) {
                continue;
            }
            let n = &self.nodes[id];
            if !(n.layer.is_some() || matches!(n.kind, Kind::Menu { .. } | Kind::Toast { .. } | Kind::Tooltip { .. })) || matches!(n.kind, Kind::Image { .. }) || n.rect.w <= 0.0 || n.rect.h <= 0.0 {
                continue;
            }
            let (dy, dx) = self.layer_offset(id);
            let r = Rect::new(n.rect.x + dx, n.rect.y + dy, n.rect.w, n.rect.h);
            if r.x < -1.5 || r.y < -1.5 || r.r() > self.w + 1.5 || r.b() > self.h + 1.5 {
                found.push(format!("OUTSIDE | {} | (its box) | {} beyond {}", self.lint_where(id), fmt(r), fmt(Rect::new(0.0, 0.0, self.w, self.h))));
            }
        }
        // controls
        let covered_ok = self.modal.is_some() || self.open_menu.is_some();
        let mut ctrls: Vec<(Id, Rect)> = Vec::new();
        for id in 0..self.nodes.len() {
            if !self.nodes[id].alive || !self.lint_visible(id) {
                continue;
            }
            let n = &self.nodes[id];
            if !matches!(n.kind, Kind::Button { .. } | Kind::Switch { .. } | Kind::Slider { .. } | Kind::Dropdown { .. } | Kind::Segmented { .. } | Kind::KeyBox { .. } | Kind::TextBox(_) | Kind::Swatch { .. }) {
                continue;
            }
            // (a link at the end of a text is as big as its text; a button with neither words nor icon is a spot)
            if n.rect.w <= 0.0 && n.rect.h <= 0.0 {
                continue;
            }
            let (dy, dx) = self.layer_offset(id);
            let r = Rect::new(n.rect.x + dx, n.rect.y + dy, n.rect.w, n.rect.h);
            let (clip, scrolled, _) = self.lint_frame(id);
            let wh = self.lint_where(id);
            let least = if matches!(n.kind, Kind::Slider { .. } | Kind::TextBox(_)) { 36.0 } else { 12.0 };
            if r.w < least || r.h < 12.0 {
                found.push(format!("SQUEEZED | {wh} | - | {}", fmt(r)));
                continue;
            }
            let side = r.x < clip.x - 1.5 || r.r() > clip.r() + 1.5;
            let updown = !scrolled && (r.y < -1.5 || r.b() > self.h + 1.5);
            if side || updown {
                found.push(format!("OUTSIDE | {wh} | - | {} beyond {}", fmt(r), fmt(clip)));
            }
            // inside the bar it stands in: not nearer to its left or right edge than the bar's own margin (29 Dec 2026:
            // Full screen lay on the edge of the video bar and no rule here saw it)
            let mut up = n.parent;
            while let Some(p) = up.filter(|&p| p != self.root) {
                let pn = &self.nodes[p];
                if matches!(pn.kind, Kind::Scroll(_)) || self.nodes[p].style.dir == Dir::Stack {
                    break;
                }
                if matches!(pn.kind, Kind::Panel { .. }) && pn.rect.w > 0.0 {
                    let b = Rect::new(pn.rect.x + pn.style.pad[0], pn.rect.y, pn.rect.w - pn.style.pad[0] - pn.style.pad[2], pn.rect.h);
                    if n.style.abs.is_none() && (n.rect.x < b.x - 1.0 || n.rect.r() > b.r() + 1.0) {
                        found.push(format!("EDGE | {wh} | - | {} in {}", fmt(n.rect), fmt(b)));
                    }
                    break;
                }
                up = pn.parent;
            }
            let vis = r.intersect(&clip);
            if vis.w < 4.0 || vis.h < 4.0 {
                continue;
            }
            if !n.enabled {
                continue;
            }
            match self.hit(vis.cx(), vis.cy()) {
                Some(h) if h == id || self.is_inside(h, id) || self.is_inside(id, h) => ctrls.push((id, r.intersect(&clip))),
                Some(h) if !covered_ok && !matches!(self.nodes[h].kind, Kind::Tooltip { .. } | Kind::Menu { .. }) => {
                    found.push(format!("COVERED | {wh} | by {} | {}", self.lint_where(h), fmt(r)));
                }
                _ => {}
            }
        }
        self.lint_seen = (boxes.len(), ctrls.len());
        for i in 0..ctrls.len() {
            for j in (i + 1)..ctrls.len() {
                let (a, b) = (ctrls[i], ctrls[j]);
                if self.is_inside(a.0, b.0) || self.is_inside(b.0, a.0) {
                    continue;
                }
                let x = a.1.intersect(&b.1);
                if x.w >= 4.0 && x.h >= 4.0 {
                    found.push(format!("OVERLAP | {} + {} | - | {} + {}", self.lint_where(a.0), self.lint_where(b.0), fmt(a.1), fmt(b.1)));
                }
            }
        }
        found
    }
}
