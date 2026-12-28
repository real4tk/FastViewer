// Design tokens: ONE token set for every look (phase 3). Every control takes its colours, sizes, corners, fonts and
// motion from here; nothing is hard-coded in a control and no control asks which look it is (the layout family is
// the only exception: which bars exist is a layout question, see `Layout`).
//
// A look = its traits (layout, glass, fonts, radii, motion style, flags) + its colours, given as the PARTS list
// that 1.x's looks and Custom looks use (WindowBg, TopBarBg, CardBg ... 58 names, plus a few 2.0 parts). The
// built-in looks and a Custom look are made the same way (looks.rs), so a Custom look can change any part of any
// look, and a .fvlook file from 1.x reads straight in.
use crate::anim::Curve;
use crate::text::TextStyle;
use crate::util::Color;

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum MotionMode {
    Full,
    Reduced,
    Off,
}

/// How a look moves (1.x's Custom look motion styles; every built-in look picks one).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MotionStyle {
    /// Windows 11: decelerate, 167/250/333 ms, no overshoot.
    Smooth,
    /// Quick, even curve, barely moves.
    Subtle,
    /// Travels further, overshoots a little and settles; buttons press in.
    Springy,
    /// Slow fades that ease in and out, hardly any movement.
    Calm,
    /// There almost at once, a short settle.
    Snappy,
}

impl MotionStyle {
    pub const ALL: [MotionStyle; 5] = [MotionStyle::Smooth, MotionStyle::Subtle, MotionStyle::Springy, MotionStyle::Calm, MotionStyle::Snappy];
    /// 1.x's ids in settings lines (customMotion / motionStyle=).
    pub fn id(self) -> &'static str {
        match self {
            MotionStyle::Smooth => "windows",
            MotionStyle::Subtle => "subtle",
            MotionStyle::Springy => "springy",
            MotionStyle::Calm => "calm",
            MotionStyle::Snappy => "snappy",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            MotionStyle::Smooth => fvlang::t("motion.smooth"),
            MotionStyle::Subtle => fvlang::t("motion.subtle"),
            MotionStyle::Springy => fvlang::t("motion.springy"),
            MotionStyle::Calm => fvlang::t("motion.calm"),
            MotionStyle::Snappy => fvlang::t("motion.snappy"),
        }
    }
    pub fn from_id(s: &str) -> Option<MotionStyle> {
        MotionStyle::ALL.iter().copied().find(|m| m.id() == s || m.name().eq_ignore_ascii_case(s))
    }
    /// The style's timing (ms x speed), curves, travel and press.
    pub fn motion(self, speed: f32) -> Motion {
        let k = speed.clamp(0.4, 3.0);
        let (f, n, s, curve, spring, squish, distance) = match self {
            MotionStyle::Smooth => (167.0, 250.0, 333.0, Curve::Out3, Curve::Spring { response: 0.32, damping: 0.78 }, 0.94, 1.0),
            MotionStyle::Subtle => (120.0, 170.0, 220.0, Curve::Out3, Curve::Spring { response: 0.26, damping: 0.95 }, 0.97, 0.3),
            MotionStyle::Springy => (200.0, 300.0, 400.0, Curve::Out3, Curve::Spring { response: 0.42, damping: 0.62 }, 0.92, 1.8),
            MotionStyle::Calm => (300.0, 450.0, 600.0, Curve::InOut3, Curve::Spring { response: 0.5, damping: 1.0 }, 1.0, 0.2),
            MotionStyle::Snappy => (100.0, 150.0, 200.0, Curve::Out3, Curve::Spring { response: 0.22, damping: 0.85 }, 0.96, 1.3),
        };
        Motion { fast: f * k, normal: n * k, slow: s * k, curve, spring, squish, distance, style: self, speed: k, mode: MotionMode::Full }
    }
}

#[derive(Clone, Debug)]
pub struct Motion {
    pub fast: f32,
    pub normal: f32,
    pub slow: f32,
    pub curve: Curve,
    /// Used where something was pushed or thrown (switch knob, press release), and for menus in a springy look.
    pub spring: Curve,
    /// Scale of a pressed button (1 = no squish).
    pub squish: f32,
    /// How far things travel when they slide in (1 = the designed distance; Subtle 0.3, Springy 1.8).
    pub distance: f32,
    pub style: MotionStyle,
    /// The Custom look's speed factor (already in fast/normal/slow; kept to show it).
    pub speed: f32,
    pub mode: MotionMode,
}

impl Motion {
    pub fn ms(&self, base: f32) -> f32 {
        match self.mode {
            MotionMode::Full => base,
            MotionMode::Reduced => base.min(self.fast),
            MotionMode::Off => 0.0,
        }
    }
    /// Slides and scales are dropped in Reduced (short fades only).
    pub fn moves(&self) -> bool {
        self.mode == MotionMode::Full
    }
    pub fn spring_or(&self, ms: f32) -> (f32, Curve) {
        match self.mode {
            MotionMode::Full => (ms, self.spring),
            _ => (self.ms(ms), self.curve),
        }
    }
    /// A slide of `d` DIPs in this style (0 when motion is reduced).
    pub fn travel(&self, d: f32) -> f32 {
        if self.moves() { d * self.distance } else { 0.0 }
    }
    /// Menus, panes, toasts: the look's curve, or its spring in a springy look (a little overshoot that settles).
    pub fn open_curve(&self, ms: f32) -> (f32, Curve) {
        if self.style == MotionStyle::Springy && self.mode == MotionMode::Full { (ms * 1.6, self.spring) } else { (self.ms(ms), self.curve) }
    }
}

/// Which bars a look has (the only "which look is it" question the viewer asks).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layout {
    /// Floating islands: three top pills, a bottom capsule with a big round main button (Halo, Liquid Glass).
    Islands,
    /// No boxes over the picture: scrims, a top row, a disc + capsule, the corner counter, the edge line (Ink).
    Ink,
    /// Windows-like: a top bar (also the title bar) and a bottom bar (Neutral, Photos, Clean, Midnight).
    Classic,
}

/// What glass panels are made of.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Glass {
    /// The surface colour, nothing behind it shows (Ink, Midnight, Photos...).
    Solid,
    /// The blurred picture behind, under the surface tint.
    Frosted,
    /// Almost fully see-through (iOS clear Liquid Glass): a faint veil, the picture sharp behind (Halo's default).
    Clear,
}

/// The slider's thumb.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SliderStyle {
    /// Windows 11: a ring (thumb colour + edge) around an accent dot.
    Ring,
    /// Halo: the played part and a plain dot give off white light.
    Glow,
    /// A plain dot in the accent colour (Ink, Liquid Glass, Midnight).
    Dot,
}

/// The big round play button in the middle of a video bar (and Halo's photo bar).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MainBtn {
    /// Glowing white ball in a dark socket (Halo).
    Halo,
    /// Solid light disc with a shadow (Ink).
    Disc,
    /// A round frosted-glass button with a bright rim (Liquid Glass).
    Glass,
    /// No big button: a plain icon button (Classic looks).
    Plain,
}

#[derive(Clone, Debug)]
pub struct Theme {
    pub dark: bool,
    pub look: LookId,
    pub layout: Layout,
    // ---------------------------------------------------------------- colours (the parts, looks.rs PARTS)
    /// Around and behind the picture (WindowBg). Alpha under 1 = a see-through window (the desktop shows).
    pub window: Color,
    /// Behind the picture while it is letterboxed (StageBg).
    pub stage: Color,
    /// Full screen background (FullBg).
    pub full: Color,
    /// Classic top bar / bottom bar (TopBarBg / BottomBarBg). Floating bars: the colour a scrim starts from.
    pub top_bar: Color,
    pub bottom_bar: Color,
    /// Floating bars, islands, the video bar, popups (FloatBg) and their edge (FloatEdge).
    pub surface: Color,
    /// The floating bars' tint while they have no colour of their own (`surface`; a Custom look: what they had before
    /// "Cards and menus" stopped colouring them).
    pub bar_fill: Color,
    /// A Custom look's colours that its owner set in 2.0.0 or later: bits of `looks::own` (29 Dec 2026). Floating bars and
    /// clear glass used to leave these colours out, so a value from before may never have shown: only one with its bit counts.
    pub own: u32,
    /// Parts whose colour isn't drawn in this look now, with the one that is (the editor's boxes).
    pub unseen: Vec<(&'static str, Color)>,
    pub surface_edge: Color,
    /// The File info pane (PanelBg / PanelEdge).
    pub panel: Color,
    pub panel_edge: Color,
    /// Settings page (PageBg): see-through Settings uses its alpha as the least dark layer.
    pub page: Color,
    /// Settings cards / rows (CardBg, CardEdge) and the chosen Settings page (NavSelected).
    pub card: Color,
    pub card_edge: Color,
    pub nav_sel: Color,
    /// Menus (MenuBg, MenuEdge, MenuHover).
    pub flyout: Color,
    pub flyout_edge: Color,
    pub menu_hover: Color,
    /// Tooltips (TipBg, TipEdge).
    pub tip: Color,
    pub tip_edge: Color,
    /// Dialogs (DialogBg, DialogEdge) and the shade behind them (DialogShade).
    pub dialog: Color,
    pub dialog_edge: Color,
    pub dim: Color,
    /// Text (TextMain), secondary text (TextSecondary), hints and disabled (TextDim), menu headings (2.0: Heading).
    pub text: Color,
    pub text2: Color,
    pub text_off: Color,
    pub heading: Color,
    /// Icons and labels on bar buttons (ControlText), pointed at (ControlHoverText).
    pub control_text: Color,
    pub control_hover_text: Color,
    pub accent: Color,
    /// Text on the accent colour (AccentText).
    pub on_accent: Color,
    /// A button you point at (HoverFill); pressed is a lighter copy.
    pub hover: Color,
    pub press: Color,
    /// Drop-downs, segmented choices, standard buttons (ControlFill, ControlEdge); outlined controls (OutlineEdge).
    pub control: Color,
    pub control_edge: Color,
    pub outline_edge: Color,
    pub divider: Color,
    /// Side arrows (ArrowBg, ArrowEdge).
    pub arrow: Color,
    pub arrow_edge: Color,
    /// The middle play button (CenterBg, CenterHover, CenterEdge).
    pub center: Color,
    pub center_hover: Color,
    pub center_edge: Color,
    /// Switches (SwitchTrack, SwitchEdge, SwitchKnob, SwitchKnobOn); the "on" track is the accent.
    pub switch_track: Color,
    pub switch_edge: Color,
    pub switch_knob: Color,
    pub switch_knob_on: Color,
    /// Sliders: the rest of the track (SliderRestFill), the thumb (SliderThumbBg) and its edge (SliderThumbEdge).
    pub track: Color,
    pub thumb: Color,
    pub thumb_edge: Color,
    pub scroll_thumb: Color,
    /// Window buttons you point at (CaptionHover, CloseHover).
    pub caption_hover: Color,
    pub close_hover: Color,
    /// Shade over a video while its controls show (ScrimFill).
    pub scrim: Color,
    /// The A-B loop band (LoopRangeFill, LoopRangeEdge).
    pub loop_fill: Color,
    pub loop_edge: Color,
    /// Glass's bright 1 px top line (2.0: Highlight; alpha 0 = none).
    pub highlight: Color,
    /// 1.x parts kept for the grid, the strip and Liquid Glass's lens (phase 4a uses the grid ones): CoverBg,
    /// StripBg, DialogFooter, ThumbPlaceholder, ThumbHover, BadgeBg, LensBg, LensEdge.
    pub cover: Color,
    pub strip: Color,
    pub dialog_footer: Color,
    pub thumb_wait: Color,
    pub thumb_hover: Color,
    pub badge: Color,
    pub lens: Color,
    pub lens_edge: Color,
    pub focus: Color,
    pub shadow: Color,
    pub selection: Color,
    // ---------------------------------------------------------------- traits
    pub glass: Glass,
    /// How frosted the glass is (the Glass slider): the blurred picture under the glass is drawn this strong
    /// (0 = none: the picture behind is sharp; 1 = fully frosted).
    pub frost: f32,
    /// Menus are glass too (frosted / clear like the bars).
    pub menu_glass: bool,
    /// The whole window is see-through and Windows blurs what is behind it (Liquid Glass; Custom "See-through").
    pub blur_behind: bool,
    /// Strength of the main button's and the slider's light (setting "Glow": Off 0 / Soft 0.5 / Full 1). Only looks
    /// with `glows` have it.
    pub glow: f32,
    pub glows: bool,
    /// Settings rows with a leading icon and the control (switches too) on the right (Halo, DIRECTION §3).
    pub row_icons: bool,
    /// An outline for accent-coloured shapes when the accent hides on the window (a black accent on a dark look):
    /// alpha 0 = not needed. Accent-coloured icons use the text colour then (`accent_fg`).
    pub accent_edge: Color,
    pub accent_fg: Color,
    /// (4d) What fills an accent shape (a primary button, an on switch, the chosen segment) and the text / knob on it:
    /// the accent, or where the accent hides on the window (a black accent on a dark look: "heavy solid black pills"),
    /// the text colour with the window's dark (or light) on it, so these never become a black or near-invisible fill.
    pub fill_accent: Color,
    pub on_fill_accent: Color,
    /// Text and icons straight over the picture get a soft shadow (Ink, Clear glass).
    pub text_shadow: bool,
    /// Ink with "Dark shade behind the controls" off: `Fill::Scrim`, `ScrimTop` and `ScrimBottom` draw nothing (they
    /// stay in the tree: the subtitles and panes find their place by them).
    pub no_shade: bool,
    /// Menu headings in capitals with this letter spacing (0 = as written).
    pub heading_caps: f32,
    /// Selected or hovered = text-coloured fill with window-coloured text (Ink).
    pub select_inverse: bool,
    /// Drop-downs, segmented choices and key boxes are outlined, not filled (Ink).
    pub outlined: bool,
    /// Drop-downs, segmented choices, rail items and key boxes are pills (radius = height / 2).
    pub pills: bool,
    /// The current rail item and list row get a short accent bar (Windows).
    pub rail_bar: bool,
    pub slider: SliderStyle,
    pub switch_edge_w: f32,
    pub main_btn: MainBtn,
    /// A soft white light at the top of see-through Settings (Halo 0.16, 0 = none).
    pub backdrop_light: f32,
    /// Classic: the bars float over the picture and fade (Clean) instead of sitting at the edges as bars.
    pub bars_float: bool,
    /// Classic: the photo controls are a full-width bottom bar (1.x) rather than a floating pill (Neutral).
    pub photo_bar_full: bool,
    /// "Soft shade behind bars" (a look setting, off by default): a faint fade behind see-through Classic bars, dark
    /// at the window's edge, gone towards the middle; it fades with the controls.
    pub bar_shade: bool,
    pub r_small: f32,
    pub r_card: f32,
    pub r_item: f32,
    pub r_menu: f32,
    /// Floating bars and pills (Radius.Float), the middle button (Radius.Center), dialogs, the window's corners.
    pub r_float: f32,
    pub r_center: f32,
    pub r_dialog: f32,
    pub r_window: f32,
    pub space: f32,
    pub body: TextStyle,
    pub body_strong: TextStyle,
    pub caption: TextStyle,
    pub subtitle: TextStyle,
    pub title: TextStyle,
    pub icon: TextStyle,
    pub icon_small: TextStyle,
    pub control_h: f32,
    pub item_h: f32,
    pub menu_pad: f32,
    pub menu_w: f32,
    pub rail_h: f32,
    /// Shortcut chips in menus: fill and outline (alpha 0 = none).
    pub chip: Color,
    pub chip_edge: Color,
    pub switch_w: f32,
    pub switch_h: f32,
    /// Line icons drawn as shapes instead of the icon font.
    pub lines: bool,
    /// Lowest dark-layer alpha behind see-through Settings (raised for 4.5:1, see `settings_dim`).
    pub settings_dim_min: f32,
    pub progress_h: f32,
    pub motion: Motion,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum LookId {
    Halo,
    Ink,
    Glass,
    Neutral,
    Photos,
    Clean,
    Midnight,
    Custom,
}

impl LookId {
    /// Every look, in the order the picker shows them (Custom last).
    pub const ALL: [LookId; 8] = [LookId::Halo, LookId::Ink, LookId::Glass, LookId::Photos, LookId::Clean, LookId::Midnight, LookId::Neutral, LookId::Custom];
    /// The built-in looks a Custom look can start from.
    pub const BASES: [LookId; 7] = [LookId::Halo, LookId::Ink, LookId::Glass, LookId::Photos, LookId::Clean, LookId::Midnight, LookId::Neutral];
    pub fn parse(s: &str) -> LookId {
        match s.trim().to_ascii_lowercase().replace(' ', "").as_str() {
            "halo" => LookId::Halo,
            "ink" => LookId::Ink,
            "glass" | "liquidglass" => LookId::Glass,
            "photos" => LookId::Photos,
            "clean" => LookId::Clean,
            "midnight" => LookId::Midnight,
            "custom" => LookId::Custom,
            _ => LookId::Neutral,
        }
    }
    pub fn try_parse(s: &str) -> Option<LookId> {
        let l = LookId::parse(s);
        if l == LookId::Neutral && !s.trim().eq_ignore_ascii_case("neutral") { None } else { Some(l) }
    }
    /// The id in settings lines and .fvlook files (1.x's ids for its looks).
    pub fn id(self) -> &'static str {
        match self {
            LookId::Halo => "Halo",
            LookId::Ink => "Ink",
            LookId::Glass => "Glass",
            LookId::Neutral => "Neutral",
            LookId::Photos => "Photos",
            LookId::Clean => "Clean",
            LookId::Midnight => "Midnight",
            LookId::Custom => "Custom",
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            LookId::Glass => fvlang::t("look.glass"),
            LookId::Halo => fvlang::t("look.halo"),
            LookId::Ink => fvlang::t("look.ink"),
            LookId::Neutral => fvlang::t("look.neutral"),
            LookId::Photos => fvlang::t("look.photos"),
            LookId::Clean => fvlang::t("look.clean"),
            LookId::Midnight => fvlang::t("look.midnight"),
            LookId::Custom => fvlang::t("look.custom"),
        }
    }
    pub fn describe(self) -> &'static str {
        match self {
            LookId::Halo => fvlang::t("look.halo.desc"),
            LookId::Ink => fvlang::t("look.ink.desc"),
            LookId::Glass => fvlang::t("look.glass.desc"),
            LookId::Photos => fvlang::t("look.photos.desc"),
            LookId::Clean => fvlang::t("look.clean.desc"),
            LookId::Midnight => fvlang::t("look.midnight.desc"),
            LookId::Neutral => fvlang::t("look.neutral.desc"),
            LookId::Custom => fvlang::t("look.custom.desc"),
        }
    }
    /// Dark and light versions (Halo, Ink and Liquid Glass are dark only... Liquid Glass has both).
    pub fn has_light(self) -> bool {
        !matches!(self, LookId::Halo | LookId::Ink)
    }
}

impl Theme {
    /// Windows 11 values: the base every look starts from (looks.rs sets the rest).
    pub fn base(dark: bool, accent: Color) -> Theme {
        let (fg, bg) = if dark { (1.0, 0.0) } else { (0.0, 1.0) };
        let _ = bg;
        let g = |v: f32, a: f32| Color::grey(v, a);
        let on_accent = if accent.luminance() > 0.35 { g(0.0, 1.0) } else { g(1.0, 1.0) };
        let window = if dark { Color::hex(0x1c1c1c) } else { Color::hex(0xf3f3f3) };
        let flyout = if dark { g(0.17, 0.97) } else { g(0.99, 0.98) };
        let flyout_edge = g(fg, if dark { 0.10 } else { 0.09 });
        let text = g(fg, if dark { 1.0 } else { 0.9 });
        let text2 = g(fg, if dark { 0.74 } else { 0.62 });
        Theme {
            dark,
            look: LookId::Neutral,
            layout: Layout::Classic,
            window,
            stage: window,
            full: g(0.0, 1.0),
            top_bar: if dark { g(0.13, 0.86) } else { g(0.98, 0.88) },
            bottom_bar: if dark { g(0.13, 0.86) } else { g(0.98, 0.88) },
            surface: if dark { g(0.13, 0.86) } else { g(0.98, 0.88) },
            bar_fill: Color::grey(0.0, 0.0),
            own: 0,
            unseen: Vec::new(),
            surface_edge: g(fg, if dark { 0.09 } else { 0.08 }),
            panel: flyout,
            panel_edge: flyout_edge,
            page: g(0.0, 0.62),
            card: g(fg, 0.0),
            card_edge: g(fg, 0.0),
            nav_sel: g(fg, 0.07),
            flyout,
            flyout_edge,
            menu_hover: g(fg, 0.07),
            tip: flyout,
            tip_edge: flyout_edge,
            dialog: flyout,
            dialog_edge: flyout_edge,
            dim: g(0.0, if dark { 0.5 } else { 0.3 }),
            text,
            text2,
            text_off: g(fg, 0.36),
            heading: text2,
            control_text: text,
            control_hover_text: text,
            accent,
            on_accent,
            hover: g(fg, 0.07),
            press: g(fg, 0.04),
            control: if dark { g(1.0, 0.065) } else { g(1.0, 0.7) },
            control_edge: g(fg, if dark { 0.09 } else { 0.12 }),
            outline_edge: g(fg, if dark { 0.18 } else { 0.25 }),
            divider: g(fg, 0.2),
            arrow: if dark { g(0.13, 0.86) } else { g(0.98, 0.88) },
            arrow_edge: g(fg, if dark { 0.09 } else { 0.08 }),
            center: g(fg, 0.09),
            center_hover: g(fg, 0.15),
            center_edge: g(fg, 0.12),
            switch_track: g(fg, 0.0),
            switch_edge: text2,
            switch_knob: text2,
            switch_knob_on: on_accent,
            track: g(fg, if dark { 0.36 } else { 0.42 }),
            thumb: if dark { Color::hex(0x454545) } else { g(1.0, 1.0) },
            thumb_edge: g(fg, 0.14),
            scroll_thumb: text2,
            caption_hover: g(fg, 0.07),
            close_hover: Color::hex(0xc42b1c),
            scrim: g(0.0, 0.0),
            loop_fill: accent.alpha(0.32),
            loop_edge: accent,
            highlight: g(1.0, 0.0),
            cover: window,
            strip: window,
            dialog_footer: window,
            thumb_wait: g(fg, 0.08),
            thumb_hover: g(fg, 0.35),
            badge: g(0.0, 0.6),
            lens: g(fg, 0.10),
            lens_edge: g(fg, 0.0),
            focus: g(fg, 1.0),
            shadow: g(0.0, if dark { 0.42 } else { 0.18 }),
            selection: accent.alpha(0.45),
            glass: Glass::Frosted,
            frost: 1.0,
            menu_glass: false,
            blur_behind: false,
            glow: 1.0,
            glows: false,
            row_icons: false,
            accent_edge: Color::grey(0.0, 0.0),
            accent_fg: Color::grey(0.0, 0.0),
            fill_accent: Color::grey(0.0, 0.0),
            on_fill_accent: Color::grey(1.0, 1.0),
            text_shadow: false,
            no_shade: false,
            heading_caps: 0.0,
            select_inverse: false,
            outlined: false,
            pills: false,
            rail_bar: true,
            slider: SliderStyle::Ring,
            switch_edge_w: 1.0,
            main_btn: MainBtn::Plain,
            backdrop_light: 0.0,
            bars_float: false,
            photo_bar_full: false,
            bar_shade: false,
            r_small: 4.0,
            r_card: 8.0,
            r_item: 4.0,
            r_menu: 8.0,
            r_float: 28.0,
            r_center: 32.0,
            r_dialog: 8.0,
            r_window: 8.0,
            space: 4.0,
            body: TextStyle::ui(14.0, 400),
            body_strong: TextStyle::ui(14.0, 600),
            caption: TextStyle::ui(12.0, 400),
            subtitle: TextStyle::ui(16.0, 600),
            title: TextStyle::ui(20.0, 600),
            icon: TextStyle::icon(16.0),
            icon_small: TextStyle::icon(12.0),
            control_h: 32.0,
            item_h: 36.0,
            menu_pad: 4.0,
            menu_w: 200.0,
            rail_h: 36.0,
            chip: g(fg, 0.0),
            chip_edge: g(fg, 0.0),
            switch_w: 40.0,
            switch_h: 20.0,
            lines: false,
            settings_dim_min: 0.62,
            progress_h: 3.0,
            motion: MotionStyle::Smooth.motion(1.0),
        }
    }

    /// The look's font for every text style (`font`), even-width digits, big titles tighter (`title_k` x size).
    pub fn use_font(&mut self, font: crate::text::Font, title_k: f32) {
        for s in [&mut self.body, &mut self.body_strong, &mut self.caption, &mut self.subtitle, &mut self.title] {
            s.font = font;
            s.tnum = font == crate::text::Font::Inter;
        }
        self.title.spacing = title_k * self.title.size;
    }

    /// Text and icons on bar buttons.
    pub fn bar_fg(&self) -> Color {
        self.control_text
    }

    /// Readable secondary text over clear glass (brighter: less behind it).
    pub fn clear(&self) -> bool {
        self.glass == Glass::Clear
    }
}

/// Windows' accent colour (a grey accent falls back to blue, as in 1.x).
pub fn windows_accent(dark: bool) -> Color {
    use windows::Win32::Graphics::Dwm::DwmGetColorizationColor;
    let mut argb = 0u32;
    let mut opaque = windows::core::BOOL(0);
    let c = if unsafe { DwmGetColorizationColor(&mut argb, &mut opaque) }.is_ok() { Color::hex(argb & 0xffffff) } else { Color::hex(0x0078d4) };
    let sat = c.r.max(c.g).max(c.b) - c.r.min(c.g).min(c.b);
    let c = if sat < 0.08 { Color::hex(0x0078d4) } else { c };
    // keep it readable as a fill behind text and as a thin line on the window colour
    if dark { c.mix(Color::grey(1.0, 1.0), 0.25) } else { c.mix(Color::grey(0.0, 1.0), 0.1) }
}

/// Windows "Show animations" setting.
pub fn windows_animations_on() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW};
    let mut on = windows::core::BOOL(1);
    unsafe {
        let _ = SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut on as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
    }
    on.as_bool()
}

impl Theme {
    /// Classic bars that are (nearly) see-through: their text needs the soft shadow, and a soft shade may go behind
    /// them ("Soft shade behind bars").
    pub fn owns(&self, bit: u32) -> bool {
        self.own & bit != 0
    }
    /// The colour of its own a floating bar has (None: the look's glass).
    pub fn bar_own(&self, top: bool) -> Option<Color> {
        let (bit, c) = if top { (crate::looks::own::TOP, self.top_bar) } else { (crate::looks::own::BOTTOM, self.bottom_bar) };
        self.owns(bit).then_some(c)
    }
    /// The bars float on their own glass here (not 1.x's bars at the window's edges).
    pub fn bars_glass(&self) -> bool {
        self.layout != Layout::Classic || !self.photo_bar_full
    }
    pub fn see_through_bars(&self) -> bool {
        self.layout == Layout::Classic && (self.top_bar.a < 0.35 || self.bottom_bar.a < 0.35)
    }
}

/// Windows "Transparency effects". Not used for Settings: the picture or video behind Settings is FastViewer's own
/// drawing, so Settings is see-through whatever this says (the user, 29 Nov). It only matters for the desktop showing
/// through a see-through window (Windows draws that part): off, the blurred glass is made with acrylic
/// (window::set_see_through), as Windows' blur is then a stale snapshot.
pub fn windows_transparency_on() -> bool {
    use windows::Win32::System::Registry::*;
    let mut v = 1u32;
    let mut n = 4u32;
    unsafe {
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            windows::core::w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            windows::core::w!("EnableTransparency"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut _ as _),
            Some(&mut n),
        );
    }
    v != 0
}

/// Windows dark mode for apps.
pub fn windows_dark() -> bool {
    use windows::Win32::System::Registry::*;
    let mut v = 1u32;
    let mut n = 4u32;
    unsafe {
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            windows::core::w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            windows::core::w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some(&mut v as *mut _ as _),
            Some(&mut n),
        );
    }
    v == 0
}

/// Dark-layer alpha behind see-through Settings (DIRECTION.md §5): text2 must keep 4.5:1 over a backdrop pixel of
/// brightness `v` (sRGB 0-1). The layer gives v·(1−a), which must not pass s, the sRGB value whose luminance is
/// (L(text2)+0.05)/4.5 − 0.05. Never below the look's `settings_dim_min`. Light looks use a white layer the same way.
pub fn settings_dim(t: &Theme, v: f32) -> f32 {
    let lin = |c: f32| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
    let srgb = |l: f32| if l <= 0.0031308 { l * 12.92 } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 };
    if !t.dark {
        // a white layer over a dark pixel: text2 (dark) needs the backdrop light enough; v is ignored (the darkest
        // pixel is assumed black): 1·a ≥ the sRGB value whose luminance is 4.5·(L(text2)+0.05) − 0.05
        // (text2 seen over an almost white layer: its own colour blended with white)
        let seen = t.text2.r * t.text2.a + (1.0 - t.text2.a);
        let need = srgb((4.5 * (lin(seen) + 0.05) - 0.05).clamp(0.0, 1.0));
        return need.max(t.settings_dim_min).min(0.95);
    }
    // text2 as seen: its colour over the (dark) layer, as grey
    let g = t.text2.r * t.text2.a;
    let need_l = ((0.2126 + 0.7152 + 0.0722) * lin(g) + 0.05) / 4.5 - 0.05;
    let s = srgb(need_l.max(0.0));
    let a = if v > s { 1.0 - s / v } else { 0.0 };
    a.max(t.settings_dim_min).min(0.95)
}

/// Contrast ratio of two opaque colours (WCAG).
pub fn contrast(a: Color, b: Color) -> f32 {
    let (la, lb) = (a.luminance(), b.luminance());
    (la.max(lb) + 0.05) / (la.min(lb) + 0.05)
}

/// `c` laid over `under` (straight alpha, sRGB blending like Direct2D).
pub fn over(c: Color, under: Color) -> Color {
    let a = c.a;
    Color::rgba(c.r * a + under.r * (1.0 - a), c.g * a + under.g * (1.0 - a), c.b * a + under.b * (1.0 - a), 1.0)
}
