// Every look as ONE token set (phase 3): traits + colours named by PARTS (1.x's 58 part names + a few of 2.0's).
//
// - Built-in looks: Halo, Ink, Liquid Glass (signature and new), Photos, Clean, Midnight (1.x's, rebuilt from their
//   own colour tables, 1.x's values), Neutral (plain Windows 11 in greys).
// - A Custom look = a built-in look (its base) + only what was changed: "Dark.<Part>" / "Light.<Part>" colours and
//   font, titleWeight, roundness, bars, seeThrough, icons, motionStyle, motionSpeed: exactly 1.x's Custom look lines
//   (settings `customBase=`, `customName=`, `custom.<key>=`) and .fvlook files, so 1.x's Custom looks carry over.
//   Keys 2.0 doesn't use are kept and written back (nothing a 1.x file says is lost).
use crate::text::Font;
use crate::theme::*;
use crate::util::Color;

// ------------------------------------------------------------------------------------------------ parts

macro_rules! parts {
    ($( $name:literal => $field:ident, $label:literal );* $(;)?) => {
        /// Every colour part (1.x's names), with the catalog key of the words the Custom look editor shows.
        pub const PARTS: &[(&str, &str)] = &[$( ($name, $label) ),*];
        pub fn part_mut<'a>(t: &'a mut Theme, name: &str) -> Option<&'a mut Color> {
            match name { $( $name => Some(&mut t.$field), )* _ => None }
        }
        pub fn part(t: &Theme, name: &str) -> Option<Color> {
            match name { $( $name => Some(t.$field), )* _ => None }
        }
    };
}

parts! {
    "Accent" => accent, "group.accent";
    "AccentText" => on_accent, "part.accentText";
    "WindowBg" => window, "part.window";
    "StageBg" => stage, "part.stage";
    "CoverBg" => cover, "part.cover";
    "FullBg" => full, "part.full";
    "TopBarBg" => top_bar, "part.topBar";
    "BottomBarBg" => bottom_bar, "part.bottomBar";
    "StripBg" => strip, "part.strip";
    "PanelBg" => panel, "part.panel";
    "PanelEdge" => panel_edge, "part.panelEdge";
    "PageBg" => page, "part.page";
    "CardBg" => card, "part.card";
    "CardEdge" => card_edge, "part.cardEdge";
    "NavSelected" => nav_sel, "part.navSel";
    "TextMain" => text, "group.text";
    "TextSecondary" => text2, "group.text2";
    "TextDim" => text_off, "part.hints";
    "Heading" => heading, "part.headings";
    "Divider" => divider, "part.dividers";
    "HoverFill" => hover, "part.hover";
    "ControlFill" => control, "part.buttons";
    "ControlEdge" => control_edge, "part.buttonEdges";
    "OutlineEdge" => outline_edge, "part.outlines";
    "ControlText" => control_text, "part.buttonText";
    "ControlHoverText" => control_hover_text, "part.buttonTextHover";
    "FloatBg" => surface, "part.float";
    "FloatEdge" => surface_edge, "part.floatEdge";
    "Highlight" => highlight, "part.glassLight";
    "MenuBg" => flyout, "part.menus";
    "MenuHover" => menu_hover, "part.menuHover";
    "MenuEdge" => flyout_edge, "part.menuEdges";
    "TipBg" => tip, "part.tips";
    "TipEdge" => tip_edge, "part.tipEdges";
    "ArrowBg" => arrow, "part.arrows";
    "ArrowEdge" => arrow_edge, "part.arrowEdges";
    "CenterBg" => center, "part.center";
    "CenterHover" => center_hover, "part.centerHover";
    "CenterEdge" => center_edge, "part.centerEdge";
    "SwitchTrack" => switch_track, "part.switchOff";
    "SwitchEdge" => switch_edge, "part.switchEdges";
    "SwitchKnob" => switch_knob, "part.switchKnobs";
    "SwitchKnobOn" => switch_knob_on, "part.switchKnobsOn";
    "SliderRestFill" => track, "part.sliderTracks";
    "SliderThumbBg" => thumb, "part.sliderKnobs";
    "SliderThumbEdge" => thumb_edge, "part.sliderKnobEdges";
    "ScrollThumb" => scroll_thumb, "part.scrollBars";
    "CaptionHover" => caption_hover, "part.captionHover";
    "CloseHover" => close_hover, "part.closeHover";
    "ScrimFill" => scrim, "part.scrim";
    "DialogShade" => dim, "part.dialogShade";
    "DialogBg" => dialog, "part.dialogs";
    "DialogEdge" => dialog_edge, "part.dialogEdges";
    "DialogFooter" => dialog_footer, "part.dialogFooter";
    "ThumbPlaceholder" => thumb_wait, "part.thumbLoading";
    "ThumbHover" => thumb_hover, "part.thumbHover";
    "BadgeBg" => badge, "part.badges";
    "LoopRangeFill" => loop_fill, "part.loopBand";
    "LoopRangeEdge" => loop_edge, "part.loopEdge";
    "LensBg" => lens, "part.lens";
    "LensEdge" => lens_edge, "part.lensEdge";
}

/// Parts that floating bars or clear glass left out until 29 Dec 2026 (the user: Bars red changed nothing on Halo). Each
/// counts there once its owner sets it: the look's "counts" line names it. So a look from before is drawn as before until then.
pub mod own {
    pub const TOP: u32 = 1;
    pub const BOTTOM: u32 = 2;
    pub const PANEL: u32 = 4;
    pub const PAGE: u32 = 8;
    pub const FLOAT: u32 = 16;
    pub const MENU: u32 = 32;
    pub const TIP: u32 = 64;
    pub const DIALOG: u32 = 128;
    pub const TEXT2: u32 = 256;
    pub const HEADING: u32 = 512;
    pub const PANEL_EDGE: u32 = 1024;
    pub const FLOAT_EDGE: u32 = 2048;
    pub const MENU_EDGE: u32 = 4096;
    pub const TIP_EDGE: u32 = 8192;
    pub const DIALOG_EDGE: u32 = 16384;
}
pub const OWN: [(&str, u32); 15] = [
    ("TopBarBg", own::TOP), ("BottomBarBg", own::BOTTOM), ("PanelBg", own::PANEL), ("PageBg", own::PAGE), ("FloatBg", own::FLOAT), ("MenuBg", own::MENU), ("TipBg", own::TIP), ("DialogBg", own::DIALOG),
    ("TextSecondary", own::TEXT2), ("Heading", own::HEADING), ("PanelEdge", own::PANEL_EDGE), ("FloatEdge", own::FLOAT_EDGE), ("MenuEdge", own::MENU_EDGE), ("TipEdge", own::TIP_EDGE), ("DialogEdge", own::DIALOG_EDGE),
];
/// Parts of 1.x that nothing in 2.0 draws, in any look: kept in the files (1.x uses them), not shown in the editor.
pub const NOT_DRAWN: [&str; 13] = ["StripBg", "BadgeBg", "StageBg", "CoverBg", "CenterBg", "CenterHover", "SwitchKnobOn", "ScrimFill", "DialogFooter", "ThumbPlaceholder", "ThumbHover", "LensBg", "LensEdge"];

/// Whether this look draws that part at all (the editor lists only those: HANDOFF, "anything that changes nothing in that
/// look is not shown there").
pub fn drawn(t: &Theme, name: &str) -> bool {
    if NOT_DRAWN.contains(&name) {
        return false;
    }
    match name {
        // Ink's Settings have lines between the rows, no cards
        "CardBg" | "CardEdge" => t.layout != Layout::Ink,
        // the chosen page: a bar beside it, or black on white
        "NavSelected" => !t.rail_bar && !t.select_inverse,
        // Ink points at a menu row in black on white
        "MenuHover" => !t.select_inverse,
        // the side arrows stand without a box in Ink
        "ArrowBg" | "ArrowEdge" => t.layout != Layout::Ink,
        // the round glass Play button; Halo's and Ink's have their own
        "CenterEdge" => t.layout != Layout::Ink && (t.layout != Layout::Islands || t.main_btn == MainBtn::Glass),
        // Halo's slider knob is the accent
        "SliderThumbBg" | "SliderThumbEdge" => t.slider != SliderStyle::Glow,
        // full screen is the window's own colour, unless that is see-through
        "FullBg" => t.window.a < 0.999,
        // stands in for the edge of buttons that have neither fill nor edge (`derive`)
        "OutlineEdge" => t.control.a < 0.05 && (t.control_edge.a - t.outline_edge.a * 0.7).abs() < 0.01,
        _ => true,
    }
}

/// The colour a main colour's box shows: that of its first part this look draws.
pub fn shown_first(t: &Theme, parts: &[&str]) -> Option<Color> {
    shown(t, parts.iter().find(|p| drawn(t, p)).or(parts.first())?)
}

/// The colour a part has on screen in this look (the editor's boxes).
pub fn shown(t: &Theme, name: &str) -> Option<Color> {
    t.unseen.iter().find(|u| u.0 == name).map(|u| u.1).or_else(|| part(t, name))
}

/// The main colours (catalog keys of name and description): one choice sets a few related parts at once (1.x's groups; every part is under "All colours").
pub const GROUPS: &[(&str, &str, &[&str])] = &[
    ("group.accent", "group.accent.desc", &["Accent"]),
    ("group.background", "group.background.desc", &["WindowBg", "StageBg", "CoverBg", "StripBg"]),
    ("group.bars", "group.bars.desc", &["TopBarBg", "BottomBarBg", "PanelBg"]),
    ("group.pages", "group.pages.desc", &["PageBg"]),
    ("group.cards", "group.cards.desc", &["CardBg", "MenuBg", "TipBg", "FloatBg", "DialogBg"]),
    ("group.text", "group.text.desc", &["TextMain", "ControlText", "ControlHoverText"]),
    ("group.text2", "group.text2.desc", &["TextSecondary", "TextDim"]),
];

pub fn part_label(name: &str) -> &'static str {
    PARTS.iter().find(|(n, _)| *n == name).map(|(_, k)| fvlang::t(k)).unwrap_or("")
}

/// "#RRGGBB" or "#AARRGGBB" (1.x's colour codes; "Transparent" too).
pub fn parse_color(v: &str) -> Option<Color> {
    let v = v.trim();
    if v.eq_ignore_ascii_case("transparent") {
        return Some(Color::grey(0.0, 0.0));
    }
    let h = v.strip_prefix('#').unwrap_or(v);
    if !h.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let n = u32::from_str_radix(h, 16).ok()?;
    let b = |s: u32| ((n >> s) & 255) as f32 / 255.0;
    match h.len() {
        6 => Some(Color::rgba(b(16), b(8), b(0), 1.0)),
        8 => Some(Color::rgba(b(16), b(8), b(0), b(24))),
        _ => None,
    }
}

pub fn color_text(c: Color) -> String {
    let q = |x: f32| (x.clamp(0.0, 1.0) * 255.0).round() as u32;
    if q(c.a) == 255 { format!("#{:02X}{:02X}{:02X}", q(c.r), q(c.g), q(c.b)) } else { format!("#{:02X}{:02X}{:02X}{:02X}", q(c.a), q(c.r), q(c.g), q(c.b)) }
}

/// Applies "Dark.Part=#..." lines of one mode (others are skipped).
fn apply_lines(t: &mut Theme, text: &str, dark: bool) {
    let prefix = if dark { "Dark." } else { "Light." };
    for item in text.split_whitespace() {
        let Some((k, v)) = item.split_once('=') else { continue };
        let Some(p) = k.strip_prefix(prefix) else { continue };
        if let (Some(slot), Some(c)) = (part_mut(t, p), parse_color(v)) {
            *slot = c;
        }
    }
}

// 1.x's own colour tables (Looks.*.xaml; a gradient is its first stop, as 1.x's Custom look reads it)
const PHOTOS: &str = "Dark.WindowBg=#202020 Dark.StageBg=#202020 Dark.CoverBg=#202020 Dark.FullBg=#000000 Dark.TopBarBg=#202020 Dark.BottomBarBg=#272727 Dark.StripBg=#202020 Dark.PanelBg=#272727 Dark.PanelEdge=#1AFFFFFF Dark.PageBg=#202020 Dark.CardBg=#2B2B2B Dark.CardEdge=#12FFFFFF Dark.NavSelected=#0FFFFFFF Dark.TextMain=#FFFFFF Dark.TextSecondary=#C5C5C5 Dark.TextDim=#9D9D9D Dark.Divider=#3A3A3A Dark.HoverFill=#0FFFFFFF Dark.ControlFill=#0FFFFFFF Dark.ControlEdge=#12FFFFFF Dark.OutlineEdge=#12FFFFFF Dark.ControlText=#FFFFFF Dark.ControlHoverText=#FFFFFF Dark.FloatBg=#F22C2C2C Dark.FloatEdge=#1FFFFFFF Dark.MenuBg=#2C2C2C Dark.MenuHover=#0FFFFFFF Dark.MenuEdge=#3A3A3A Dark.TipBg=#2C2C2C Dark.TipEdge=#3A3A3A Dark.ArrowBg=#F02B2B2B Dark.ArrowEdge=#17FFFFFF Dark.CenterBg=#17FFFFFF Dark.CenterHover=#26FFFFFF Dark.CenterEdge=#1FFFFFFF Dark.SwitchTrack=#0AFFFFFF Dark.SwitchEdge=#9AFFFFFF Dark.SwitchKnob=#D0D0D0 Dark.SwitchKnobOn=#000000 Dark.SliderRestFill=#8BFFFFFF Dark.SliderThumbBg=#454545 Dark.SliderThumbEdge=#24FFFFFF Dark.ScrollThumb=#8BFFFFFF Dark.CaptionHover=#0FFFFFFF Dark.CloseHover=#C42B1C Dark.AccentText=#000000 Dark.ScrimFill=#4D000000 Dark.DialogShade=#99000000 Dark.DialogBg=#2B2B2B Dark.DialogEdge=#3A3A3A Dark.DialogFooter=#202020 Dark.ThumbPlaceholder=#2B2B2B Dark.ThumbHover=#5AFFFFFF Dark.BadgeBg=#A01C1C1C Dark.LoopRangeFill=#55FFFFFF Dark.LoopRangeEdge=#99FFFFFF Dark.LensBg=#0FFFFFFF Dark.LensEdge=#00000000 \
Light.WindowBg=#F3F3F3 Light.StageBg=#F3F3F3 Light.CoverBg=#F3F3F3 Light.FullBg=#000000 Light.TopBarBg=#F3F3F3 Light.BottomBarBg=#EBEBEB Light.StripBg=#F3F3F3 Light.PanelBg=#F9F9F9 Light.PanelEdge=#14000000 Light.PageBg=#F3F3F3 Light.CardBg=#FBFBFB Light.CardEdge=#14000000 Light.NavSelected=#0A000000 Light.TextMain=#1A1A1A Light.TextSecondary=#5D5D5D Light.TextDim=#6E6E6E Light.Divider=#D6D6D6 Light.HoverFill=#0A000000 Light.ControlFill=#B3FFFFFF Light.ControlEdge=#14000000 Light.OutlineEdge=#14000000 Light.ControlText=#1A1A1A Light.ControlHoverText=#1A1A1A Light.FloatBg=#F5FBFBFB Light.FloatEdge=#14000000 Light.MenuBg=#F9F9F9 Light.MenuHover=#0A000000 Light.MenuEdge=#E0E0E0 Light.TipBg=#F9F9F9 Light.TipEdge=#E0E0E0 Light.ArrowBg=#F0FBFBFB Light.ArrowEdge=#14000000 Light.CenterBg=#17FFFFFF Light.CenterHover=#26FFFFFF Light.CenterEdge=#1FFFFFFF Light.SwitchTrack=#0A000000 Light.SwitchEdge=#9A000000 Light.SwitchKnob=#5A5A5A Light.SwitchKnobOn=#FFFFFF Light.SliderRestFill=#8B000000 Light.SliderThumbBg=#FFFFFF Light.SliderThumbEdge=#24000000 Light.ScrollThumb=#8B000000 Light.CaptionHover=#0F000000 Light.CloseHover=#C42B1C Light.AccentText=#FFFFFF Light.ScrimFill=#33000000 Light.DialogShade=#66000000 Light.DialogBg=#FFFFFF Light.DialogEdge=#E0E0E0 Light.DialogFooter=#F3F3F3 Light.ThumbPlaceholder=#E3E3E3 Light.ThumbHover=#66000000 Light.BadgeBg=#A01C1C1C Light.LoopRangeFill=#40000000 Light.LoopRangeEdge=#80000000 Light.LensBg=#0A000000 Light.LensEdge=#00000000";

const CLEAN: &str = "Dark.WindowBg=#121212 Dark.StageBg=#121212 Dark.CoverBg=#121212 Dark.FullBg=#000000 Dark.TopBarBg=#B3000000 Dark.BottomBarBg=#B3000000 Dark.StripBg=#00000000 Dark.PanelBg=#181818 Dark.PanelEdge=#00000000 Dark.PageBg=#121212 Dark.CardBg=#1A1A1A Dark.CardEdge=#00000000 Dark.NavSelected=#14FFFFFF Dark.TextMain=#EDEDED Dark.TextSecondary=#9A9A9A Dark.TextDim=#8F8F8F Dark.Divider=#2A2A2A Dark.HoverFill=#14FFFFFF Dark.ControlFill=#00000000 Dark.ControlEdge=#00000000 Dark.OutlineEdge=#66FFFFFF Dark.ControlText=#D6D6D6 Dark.ControlHoverText=#FFFFFF Dark.FloatBg=#B3141414 Dark.FloatEdge=#00000000 Dark.MenuBg=#1C1C1C Dark.MenuHover=#14FFFFFF Dark.MenuEdge=#262626 Dark.TipBg=#1C1C1C Dark.TipEdge=#262626 Dark.ArrowBg=#B3000000 Dark.ArrowEdge=#00000000 Dark.CenterBg=#4D000000 Dark.CenterHover=#73000000 Dark.CenterEdge=#00000000 Dark.SwitchTrack=#14FFFFFF Dark.SwitchEdge=#66FFFFFF Dark.SwitchKnob=#BDBDBD Dark.SwitchKnobOn=#000000 Dark.SliderRestFill=#59FFFFFF Dark.SliderThumbBg=#EDEDED Dark.SliderThumbEdge=#00000000 Dark.ScrollThumb=#59FFFFFF Dark.CaptionHover=#14FFFFFF Dark.CloseHover=#C42B1C Dark.AccentText=#000000 Dark.ScrimFill=#33000000 Dark.DialogShade=#99000000 Dark.DialogBg=#1C1C1C Dark.DialogEdge=#262626 Dark.DialogFooter=#161616 Dark.ThumbPlaceholder=#1E1E1E Dark.ThumbHover=#59FFFFFF Dark.BadgeBg=#99000000 Dark.LoopRangeFill=#40FFFFFF Dark.LoopRangeEdge=#80FFFFFF Dark.LensBg=#14FFFFFF Dark.LensEdge=#00000000 \
Light.WindowBg=#FAFAFA Light.StageBg=#FAFAFA Light.CoverBg=#FAFAFA Light.FullBg=#000000 Light.TopBarBg=#EBFFFFFF Light.BottomBarBg=#EBFFFFFF Light.StripBg=#00000000 Light.PanelBg=#F2F2F2 Light.PanelEdge=#00000000 Light.PageBg=#FAFAFA Light.CardBg=#F0F0F0 Light.CardEdge=#00000000 Light.NavSelected=#0F000000 Light.TextMain=#1C1C1C Light.TextSecondary=#5E5E5E Light.TextDim=#666666 Light.Divider=#E3E3E3 Light.HoverFill=#0F000000 Light.ControlFill=#00000000 Light.ControlEdge=#00000000 Light.OutlineEdge=#73000000 Light.ControlText=#333333 Light.ControlHoverText=#000000 Light.FloatBg=#D9FFFFFF Light.FloatEdge=#00000000 Light.MenuBg=#FCFCFC Light.MenuHover=#0F000000 Light.MenuEdge=#E6E6E6 Light.TipBg=#FCFCFC Light.TipEdge=#E6E6E6 Light.ArrowBg=#80FFFFFF Light.ArrowEdge=#00000000 Light.CenterBg=#4D000000 Light.CenterHover=#73000000 Light.CenterEdge=#00000000 Light.SwitchTrack=#0F000000 Light.SwitchEdge=#73000000 Light.SwitchKnob=#6B6B6B Light.SwitchKnobOn=#FFFFFF Light.SliderRestFill=#4D000000 Light.SliderThumbBg=#333333 Light.SliderThumbEdge=#00000000 Light.ScrollThumb=#59000000 Light.CaptionHover=#0F000000 Light.CloseHover=#C42B1C Light.AccentText=#FFFFFF Light.ScrimFill=#26000000 Light.DialogShade=#59000000 Light.DialogBg=#FFFFFF Light.DialogEdge=#E6E6E6 Light.DialogFooter=#F7F7F7 Light.ThumbPlaceholder=#EBEBEB Light.ThumbHover=#59000000 Light.BadgeBg=#99000000 Light.LoopRangeFill=#33000000 Light.LoopRangeEdge=#73000000 Light.LensBg=#0F000000 Light.LensEdge=#00000000";

const GLASS: &str = "Dark.WindowBg=#9E141418 Dark.StageBg=#59000000 Dark.CoverBg=#00000000 Dark.FullBg=#000000 Dark.TopBarBg=#1FFFFFFF Dark.BottomBarBg=#0AFFFFFF Dark.StripBg=#00000000 Dark.PanelBg=#1CFFFFFF Dark.PanelEdge=#80FFFFFF Dark.PageBg=#F01C1C21 Dark.CardBg=#1CFFFFFF Dark.CardEdge=#99FFFFFF Dark.NavSelected=#00000000 Dark.TextMain=#F5F5F7 Dark.TextSecondary=#B3EBEBF5 Dark.TextDim=#A6EBEBF5 Dark.Divider=#1FFFFFFF Dark.HoverFill=#17FFFFFF Dark.ControlFill=#1FFFFFFF Dark.ControlEdge=#80FFFFFF Dark.OutlineEdge=#80FFFFFF Dark.ControlText=#F5F5F7 Dark.ControlHoverText=#FFFFFF Dark.FloatBg=#E62C2C33 Dark.FloatEdge=#99FFFFFF Dark.MenuBg=#F5262629 Dark.MenuHover=#17FFFFFF Dark.MenuEdge=#2EFFFFFF Dark.TipBg=#F5262629 Dark.TipEdge=#2EFFFFFF Dark.ArrowBg=#8C1C1C1E Dark.ArrowEdge=#4DFFFFFF Dark.CenterBg=#33FFFFFF Dark.CenterHover=#4DFFFFFF Dark.CenterEdge=#66FFFFFF Dark.SwitchTrack=#52787880 Dark.SwitchEdge=#00000000 Dark.SwitchKnob=#FFFFFF Dark.SwitchKnobOn=#FFFFFF Dark.SliderRestFill=#2EFFFFFF Dark.SliderThumbBg=#FFFFFF Dark.SliderThumbEdge=#26000000 Dark.ScrollThumb=#59FFFFFF Dark.CaptionHover=#17FFFFFF Dark.CloseHover=#FF453A Dark.Accent=#0071E3 Dark.AccentText=#FFFFFF Dark.ScrimFill=#40000000 Dark.DialogShade=#66000000 Dark.DialogBg=#F22A2A30 Dark.DialogEdge=#33FFFFFF Dark.DialogFooter=#14FFFFFF Dark.ThumbPlaceholder=#1FFFFFFF Dark.ThumbHover=#80FFFFFF Dark.BadgeBg=#8C000000 Dark.LoopRangeFill=#40FFFFFF Dark.LoopRangeEdge=#80FFFFFF Dark.LensBg=#4DFFFFFF Dark.LensEdge=#99FFFFFF \
Light.WindowBg=#9EF5F5F7 Light.StageBg=#66F2F2F7 Light.CoverBg=#00000000 Light.FullBg=#000000 Light.TopBarBg=#8CFFFFFF Light.BottomBarBg=#66FFFFFF Light.StripBg=#00000000 Light.PanelBg=#B3FFFFFF Light.PanelEdge=#FFFFFFFF Light.PageBg=#F0F2F2F6 Light.CardBg=#B3FFFFFF Light.CardEdge=#FFFFFFFF Light.NavSelected=#00000000 Light.TextMain=#1D1D1F Light.TextSecondary=#C23C3C43 Light.TextDim=#C23C3C43 Light.Divider=#263C3C43 Light.HoverFill=#14000000 Light.ControlFill=#B3FFFFFF Light.ControlEdge=#FFFFFFFF Light.OutlineEdge=#FFFFFFFF Light.ControlText=#1D1D1F Light.ControlHoverText=#000000 Light.FloatBg=#F0FFFFFF Light.FloatEdge=#FFFFFFFF Light.MenuBg=#F7FBFBFD Light.MenuHover=#14000000 Light.MenuEdge=#1F000000 Light.TipBg=#F7FBFBFD Light.TipEdge=#1F000000 Light.ArrowBg=#B3FFFFFF Light.ArrowEdge=#FFFFFFFF Light.CenterBg=#33FFFFFF Light.CenterHover=#4DFFFFFF Light.CenterEdge=#66FFFFFF Light.SwitchTrack=#29787880 Light.SwitchEdge=#00000000 Light.SwitchKnob=#FFFFFF Light.SwitchKnobOn=#FFFFFF Light.SliderRestFill=#293C3C43 Light.SliderThumbBg=#FFFFFF Light.SliderThumbEdge=#26000000 Light.ScrollThumb=#593C3C43 Light.CaptionHover=#14000000 Light.CloseHover=#FF3B30 Light.Accent=#0071E3 Light.AccentText=#FFFFFF Light.ScrimFill=#33000000 Light.DialogShade=#40000000 Light.DialogBg=#F7FFFFFF Light.DialogEdge=#1F000000 Light.DialogFooter=#0A000000 Light.ThumbPlaceholder=#1F000000 Light.ThumbHover=#80000000 Light.BadgeBg=#8C000000 Light.LoopRangeFill=#33000000 Light.LoopRangeEdge=#66000000 Light.LensBg=#FFFFFFFF Light.LensEdge=#FFFFFFFF";

const MIDNIGHT: &str = "Dark.WindowBg=#000000 Dark.StageBg=#000000 Dark.CoverBg=#000000 Dark.FullBg=#000000 Dark.TopBarBg=#000000 Dark.BottomBarBg=#000000 Dark.StripBg=#000000 Dark.PanelBg=#000000 Dark.PanelEdge=#1F1F1F Dark.PageBg=#000000 Dark.CardBg=#000000 Dark.CardEdge=#141414 Dark.NavSelected=#00000000 Dark.TextMain=#FFFFFF Dark.TextSecondary=#8C8C8C Dark.TextDim=#7A7A7A Dark.Divider=#1F1F1F Dark.HoverFill=#00000000 Dark.ControlFill=#00000000 Dark.ControlEdge=#00000000 Dark.OutlineEdge=#555555 Dark.ControlText=#7A7A7A Dark.ControlHoverText=#FFFFFF Dark.FloatBg=#E6000000 Dark.FloatEdge=#00000000 Dark.MenuBg=#0A0A0A Dark.MenuHover=#141414 Dark.MenuEdge=#262626 Dark.TipBg=#111111 Dark.TipEdge=#333333 Dark.ArrowBg=#D9000000 Dark.ArrowEdge=#00000000 Dark.CenterBg=#00000000 Dark.CenterHover=#26000000 Dark.CenterEdge=#00000000 Dark.SwitchTrack=#00000000 Dark.SwitchEdge=#555555 Dark.SwitchKnob=#7A7A7A Dark.SwitchKnobOn=#000000 Dark.SliderRestFill=#333333 Dark.SliderThumbBg=#000000 Dark.SliderThumbEdge=#555555 Dark.ScrollThumb=#3A3A3A Dark.CaptionHover=#141414 Dark.CloseHover=#C42B1C Dark.Accent=#FFFFFF Dark.AccentText=#000000 Dark.ScrimFill=#33000000 Dark.DialogShade=#CC000000 Dark.DialogBg=#000000 Dark.DialogEdge=#333333 Dark.DialogFooter=#000000 Dark.ThumbPlaceholder=#111111 Dark.ThumbHover=#7A7A7A Dark.BadgeBg=#B3000000 Dark.LoopRangeFill=#33FFFFFF Dark.LoopRangeEdge=#80FFFFFF Dark.LensBg=#00000000 Dark.LensEdge=#00000000 \
Light.WindowBg=#FFFFFF Light.StageBg=#FFFFFF Light.CoverBg=#FFFFFF Light.FullBg=#000000 Light.TopBarBg=#FFFFFF Light.BottomBarBg=#FFFFFF Light.StripBg=#FFFFFF Light.PanelBg=#FFFFFF Light.PanelEdge=#E6E6E6 Light.PageBg=#FFFFFF Light.CardBg=#FFFFFF Light.CardEdge=#F0F0F0 Light.NavSelected=#00000000 Light.TextMain=#000000 Light.TextSecondary=#6A6A6A Light.TextDim=#767676 Light.Divider=#EDEDED Light.HoverFill=#00000000 Light.ControlFill=#00000000 Light.ControlEdge=#00000000 Light.OutlineEdge=#AAAAAA Light.ControlText=#8A8A8A Light.ControlHoverText=#000000 Light.FloatBg=#E6FFFFFF Light.FloatEdge=#00000000 Light.MenuBg=#FFFFFF Light.MenuHover=#F2F2F2 Light.MenuEdge=#E0E0E0 Light.TipBg=#FFFFFF Light.TipEdge=#CCCCCC Light.ArrowBg=#D9FFFFFF Light.ArrowEdge=#00000000 Light.CenterBg=#00000000 Light.CenterHover=#26000000 Light.CenterEdge=#00000000 Light.SwitchTrack=#00000000 Light.SwitchEdge=#AAAAAA Light.SwitchKnob=#8A8A8A Light.SwitchKnobOn=#FFFFFF Light.SliderRestFill=#DDDDDD Light.SliderThumbBg=#FFFFFF Light.SliderThumbEdge=#AAAAAA Light.ScrollThumb=#CCCCCC Light.CaptionHover=#F2F2F2 Light.CloseHover=#C42B1C Light.Accent=#000000 Light.AccentText=#FFFFFF Light.ScrimFill=#26000000 Light.DialogShade=#CCFFFFFF Light.DialogBg=#FFFFFF Light.DialogEdge=#CCCCCC Light.DialogFooter=#FFFFFF Light.ThumbPlaceholder=#F2F2F2 Light.ThumbHover=#8A8A8A Light.BadgeBg=#B3000000 Light.LoopRangeFill=#26000000 Light.LoopRangeEdge=#66000000 Light.LensBg=#00000000 Light.LensEdge=#00000000";

// ------------------------------------------------------------------------------------------------ building

/// What a look's token set depends on besides the look itself.
#[derive(Clone, Debug)]
pub struct Opts {
    pub dark: bool,
    /// Windows' accent (for looks that follow it).
    pub accent: Color,
    /// Halo's glow setting 0 Off / 1 Soft / 2 Full.
    pub glow: u32,
    /// Halo's bars: clear (true) or frosted.
    pub clear: bool,
    /// The Glass slider, 0 (clear) .. 1 (frosted).
    pub frost: f32,
}

impl Opts {
    pub fn now(dark: bool, glow: u32, frost: f32) -> Opts {
        Opts { dark, accent: windows_accent(dark), glow, clear: frost < 0.5, frost: frost.clamp(0.0, 1.0) }
    }
}

/// Radii from one "roundness" (1.x: Control 0.55r, Float r, Card 0.85r, Center min(40, 2.2r), Dialog 1.15r,
/// Window 0.65r).
fn set_roundness(t: &mut Theme, r: f32) {
    let r = r.clamp(0.0, 24.0);
    t.r_small = (r * 0.55).round();
    t.r_item = (r * 0.55).round();
    t.r_float = r;
    t.r_card = (r * 0.85).round();
    t.r_menu = (r * 0.85).round();
    t.r_center = (r * 2.2).round().min(40.0);
    t.r_dialog = (r * 1.15).round();
    t.r_window = (r * 0.65).round();
}

/// Tokens that follow from others (after the parts are set).
fn derive(t: &mut Theme) {
    // an accent that hides on the window (a black accent on a dark look, 1.x allows it): its shapes get an outline in
    // the text colour and accent-coloured icons use the text colour, so selected / on states stay visible
    let win = over(t.window, if t.dark { Color::grey(0.0, 1.0) } else { Color::grey(1.0, 1.0) });
    let hides = contrast(over(t.accent, win), win) < 1.6;
    t.accent_edge = if hides { t.text.alpha(0.45) } else { Color::grey(0.0, 0.0) };
    t.accent_fg = if hides { t.text } else { t.accent };
    // filled shapes (accent buttons, on switches, the chosen segment) keep the look's own accent, even one that hides:
    // a black accent can be picked on purpose (12 Dec 2026; 4d chat 1 had swapped it for the text colour)
    let _ = hides;
    t.fill_accent = t.accent;
    t.on_fill_accent = t.on_accent;
    // see-through bars (a Custom look's transparent bars, Liquid Glass): text and icons over the picture get the soft
    // shadow (like Ink and Clear glass), the user's colours stay as they are
    if t.see_through_bars() {
        t.text_shadow = true;
    }
    // flat looks (Clean, Midnight, Custom looks on them) give their boxes no fill and no edge: drop-downs, choices and
    // text boxes then read as loose words; they take a softened OutlineEdge (1.x's outlined controls)
    if t.control.a < 0.05 && t.control_edge.a < 0.05 {
        t.control_edge = t.outline_edge.alpha(t.outline_edge.a * 0.7);
    }
    // an edge (or an off switch) the same colour as the card it sits on (light Liquid Glass: white on white) gets the
    // text colour at low strength instead, so boxes and switches keep their shape
    let card = over(t.card, over(t.page, win));
    if !t.dark && contrast(over(t.control_edge, card), card) < 1.2 && contrast(over(t.control, card), card) < 1.2 {
        t.control_edge = t.text.alpha(0.22);
    }
    if !t.dark && contrast(over(t.switch_edge, card), card) < 1.3 && contrast(over(t.switch_track, card), card) < 1.3 {
        t.switch_edge = t.text.alpha(0.4);
    }
    // an off switch drawn only by its edge needs 3:1 (Midnight's #555 on black was 2.6:1)
    if t.dark && contrast(over(t.switch_track, card), card) < 1.3 && contrast(over(t.switch_edge, card), card) < 3.0 {
        t.switch_edge = t.text.alpha(0.55);
    }
    // the chosen Settings page needs a visible pill (Liquid Glass has none: white text on its light frost)
    if t.nav_sel.a < 0.04 && !t.select_inverse {
        t.nav_sel = if t.dark { Color::grey(0.0, 0.28) } else { Color::grey(0.0, 0.08) };
    }
    // Settings rows without cards (Neutral) sit straight on the picture: a darker layer behind them
    if t.card.a < 0.05 && t.dark {
        t.settings_dim_min = t.settings_dim_min.max(0.72);
    }
    t.press = t.hover.alpha(0.6);
    t.selection = t.accent.alpha(0.45);
    t.focus = t.text;
    if t.heading.a == 0.0 {
        t.heading = t.text2;
    }
}

/// Dark or light for a look: its own choice (1.x's lookMode), else Windows'; looks without light are always dark.
/// Tests: `--theme light|dark`.
pub fn is_dark(s: &crate::settings::Settings, look: LookId, custom: Option<&CustomLook>) -> bool {
    let base = if look == LookId::Custom { custom.map(|c| c.base).unwrap_or(LookId::Halo) } else { look };
    if !base.has_light() {
        return true;
    }
    if let Some(t) = crate::util::arg("--theme") {
        return t != "light";
    }
    match s.look_mode {
        1 => true,
        2 => false,
        _ => windows_dark(),
    }
}

/// The token set the settings ask for (`--look` overrides the look in tests).
pub fn from_settings(s: &crate::settings::Settings) -> Theme {
    let look = crate::util::arg("--look").map(|l| LookId::parse(&l)).unwrap_or_else(|| LookId::parse(&s.look));
    let custom = CustomLook::from_settings(s);
    let dark = is_dark(s, look, custom.as_ref());
    let mut t = theme(look, &Opts::now(dark, s.glow, s.glass), custom.as_ref());
    t.motion.mode = crate::viewer::motion_of(&s.animations);
    t.no_shade = !s.shade && t.layout == crate::theme::Layout::Ink;
    t
}

/// The look's token set (a Custom look: its base + `custom`).
pub fn theme(look: LookId, o: &Opts, custom: Option<&CustomLook>) -> Theme {
    if look == LookId::Custom {
        let c = custom.cloned().unwrap_or_default();
        return custom_theme(&c, o);
    }
    let dark = o.dark || !look.has_light();
    let mut t = Theme::base(dark, o.accent);
    t.look = look;
    match look {
        LookId::Halo => halo(&mut t, o),
        LookId::Ink => ink(&mut t),
        LookId::Glass => glass(&mut t),
        LookId::Photos => photos(&mut t),
        LookId::Clean => clean(&mut t),
        LookId::Midnight => midnight(&mut t),
        LookId::Neutral | LookId::Custom => neutral(&mut t),
    }
    // the Glass slider: how much of the blurred picture lies under every glass surface (every look: at least the
    // Settings page is glass in each)
    t.frost = o.frost;
    t.bar_fill = t.surface;
    derive(&mut t);
    t
}

fn neutral(t: &mut Theme) {
    // plain Windows 11 in greys: the 1a look, now with neutral (non-accent) highlights for a calm, photo-first feel
    // (Photos is the one that follows Windows' accent colour)
    t.accent = if t.dark { Color::hex(0xE8E8E8) } else { Color::hex(0x1F1F1F) };
    t.on_accent = if t.dark { Color::grey(0.0, 1.0) } else { Color::grey(1.0, 1.0) };
    t.switch_knob_on = t.on_accent;
    t.loop_fill = t.accent.alpha(0.32);
    t.loop_edge = t.accent;
    t.layout = Layout::Classic;
    t.glass = Glass::Frosted;
    t.r_float = 28.0;
    t.motion = MotionStyle::Smooth.motion(1.0);
}

fn halo(t: &mut Theme, o: &Opts) {
    let w = |a: f32| Color::grey(1.0, a);
    t.layout = Layout::Islands;
    t.row_icons = true;
    t.accent = Color::hex(0xF2F2F2);
    t.on_accent = Color::grey(0.0, 1.0);
    t.title.size = 30.0;
    t.use_font(Font::Inter, -0.02); // titles: 30/600 at -0.6
    t.lines = true;
    t.highlight = w(0.10);
    t.window = Color::hex(0x0B0B0C);
    t.stage = t.window;
    t.surface = Color::rgba(18.0 / 255.0, 18.0 / 255.0, 20.0 / 255.0, 0.56);
    t.surface_edge = w(0.08);
    t.top_bar = t.surface;
    t.bottom_bar = t.surface;
    t.arrow = t.surface;
    t.arrow_edge = w(0.08);
    t.flyout = Color::rgba(22.0 / 255.0, 22.0 / 255.0, 24.0 / 255.0, 0.90); // 1b: 0.80 read as too see-through over the pane
    t.flyout_edge = w(0.08);
    t.panel = t.flyout;
    t.panel_edge = t.flyout_edge;
    t.tip = t.flyout;
    t.tip_edge = t.flyout_edge;
    t.dialog = t.flyout;
    t.dialog_edge = t.flyout_edge;
    t.text = Color::hex(0xF4F4F4);
    t.text2 = w(0.62);
    t.text_off = w(0.32);
    t.heading = w(0.45);
    t.control_text = t.text;
    t.control_hover_text = t.text;
    t.hover = w(0.10);
    t.menu_hover = w(0.10);
    t.caption_hover = w(0.10);
    t.control = w(0.08);
    t.control_edge = w(0.08);
    t.outline_edge = w(0.18);
    t.divider = w(0.14);
    t.track = w(0.18);
    t.switch_track = w(0.16);
    t.switch_edge = w(0.0);
    t.switch_knob = w(1.0);
    t.switch_knob_on = Color::hex(0x111111);
    t.shadow = Color::grey(0.0, 0.45);
    t.card = w(0.06);
    t.card_edge = w(0.08);
    t.nav_sel = w(0.11);
    t.r_card = 20.0;
    t.r_float = 22.0;
    t.r_center = 32.0;
    t.r_dialog = 22.0;
    t.r_window = 8.0;
    // Halo's glass keeps Clear's calm shades at every point of the Glass slider; the slider only adds the blurred
    // picture under them (1 Dec 2026 report: Frosted showed colour bands over black, grey pills and text that was
    // hard to read over a bright frame; Frosted has to stay readable and look as calm as Clear).
    t.glass = Glass::Clear;
    t.text_shadow = true;
    t.menu_glass = true;
    t.glows = true;
    t.glow = crate::viewer::glow_k(o.glow);
    t.heading_caps = 0.8;
    t.pills = true;
    t.rail_bar = false;
    t.slider = SliderStyle::Glow;
    t.main_btn = MainBtn::Halo;
    t.backdrop_light = 0.16;
    t.r_item = 12.0;
    t.r_menu = 22.0;
    t.item_h = 36.0;
    t.menu_pad = 8.0;
    t.menu_w = 316.0;
    t.rail_h = 40.0;
    t.chip = w(0.07);
    t.switch_w = 40.0;
    t.switch_h = 22.0;
    t.dim = Color::grey(0.0, 0.55);
    t.loop_fill = w(0.32);
    t.loop_edge = w(1.0);
    t.progress_h = 4.0;
    t.motion = MotionStyle::Smooth.motion(1.0);
}

fn ink(t: &mut Theme) {
    let w = |a: f32| Color::grey(1.0, a);
    t.layout = Layout::Ink;
    t.accent = Color::hex(0xF2F2F2);
    t.on_accent = Color::grey(0.0, 1.0);
    t.title.size = 48.0;
    t.use_font(Font::Inter, -0.04); // titles: 48/600 at -2
    t.lines = true;
    t.settings_dim_min = 0.86; // sharp picture under black 86%: text2 #8F8F8F stays 4.5:1 over pure white
    t.window = Color::hex(0x000000);
    t.stage = t.window;
    t.surface = Color::hex(0x0A0A0A);
    t.surface_edge = w(0.10);
    t.top_bar = Color::grey(0.0, 0.74); // the top scrim starts here
    t.bottom_bar = Color::grey(0.0, 0.78);
    t.arrow = w(0.0);
    t.arrow_edge = w(0.0);
    t.flyout = Color::hex(0x0A0A0A);
    t.flyout_edge = w(0.10);
    t.panel = t.flyout;
    t.panel_edge = t.flyout_edge;
    t.tip = t.flyout;
    t.tip_edge = t.flyout_edge;
    t.dialog = t.flyout;
    t.dialog_edge = t.flyout_edge;
    t.text = Color::hex(0xF2F2F2);
    t.text2 = Color::hex(0x8F8F8F);
    t.text_off = Color::hex(0x5A5A5A);
    t.heading = Color::hex(0x7A7A7A);
    t.control_text = t.text;
    t.control_hover_text = t.text;
    t.hover = w(0.10);
    t.menu_hover = t.text; // inverse
    t.caption_hover = w(0.10);
    t.control = w(0.0);
    t.control_edge = w(0.18);
    t.outline_edge = w(0.18);
    t.divider = w(0.20);
    t.track = w(0.18);
    t.switch_track = w(0.0);
    t.switch_edge = Color::hex(0x6A6A6A);
    t.switch_knob = Color::hex(0x9A9A9A);
    t.switch_knob_on = Color::grey(0.0, 1.0);
    t.switch_edge_w = 1.5;
    t.shadow = Color::grey(0.0, 0.60);
    t.card = w(0.0);
    t.card_edge = w(0.10);
    t.nav_sel = t.text;
    t.r_card = 16.0;
    t.r_float = 26.0;
    t.r_dialog = 16.0;
    t.glass = Glass::Solid;
    t.text_shadow = true;
    t.heading_caps = 1.0;
    t.select_inverse = true;
    t.outlined = true;
    t.pills = true;
    t.rail_bar = false;
    t.main_btn = MainBtn::Disc;
    t.r_item = 10.0;
    t.r_menu = 16.0;
    t.item_h = 40.0;
    t.menu_pad = 6.0;
    t.menu_w = 310.0;
    t.rail_h = 38.0;
    t.chip_edge = w(0.18);
    t.switch_w = 44.0;
    t.switch_h = 24.0;
    t.dim = Color::grey(0.0, 0.70);
    t.loop_fill = w(0.45);
    t.loop_edge = w(1.0);
    t.progress_h = 4.0;
    t.motion = MotionStyle::Calm.motion(1.0);
    // Ink's calm is quicker than 1.x's Calm (DIRECTION §4: fades and short slides, 167/250 ms, Out3)
    t.motion.fast = 167.0;
    t.motion.normal = 250.0;
    t.motion.slow = 333.0;
    t.motion.curve = crate::anim::Curve::Out3;
    t.motion.squish = 0.96;
}

fn glass(t: &mut Theme) {
    // Liquid Glass 2.0 (ideas from design-refs\02, visionOS): light frosted islands with a bright rim floating over
    // the picture, a round glass main button, a floating icon rail in Settings, a glass lens behind the chosen item,
    // springy motion. 1.x's colours; the window itself is see-through over the blurred desktop (like 1.x).
    apply_lines(t, GLASS, t.dark);
    t.layout = Layout::Islands;
    t.title.size = 30.0;
    t.use_font(Font::Inter, -0.02);
    t.lines = true;
    t.glass = Glass::Frosted;
    t.menu_glass = true;
    t.blur_behind = true;
    t.highlight = if t.dark { Color::grey(1.0, 0.22) } else { Color::grey(1.0, 0.9) };
    // islands: a lighter frost than Halo's (white tint over the blur, not a dark one)
    t.surface = if t.dark { Color::rgba(0.20, 0.20, 0.23, 0.42) } else { Color::rgba(1.0, 1.0, 1.0, 0.55) };
    t.surface_edge = if t.dark { Color::grey(1.0, 0.20) } else { Color::grey(1.0, 0.85) };
    t.top_bar = t.surface;
    t.bottom_bar = t.surface;
    t.arrow = t.surface;
    t.arrow_edge = t.surface_edge;
    t.heading = t.text2;
    t.card = if t.dark { Color::grey(1.0, 0.08) } else { Color::grey(1.0, 0.55) };
    t.card_edge = t.surface_edge;
    t.nav_sel = t.lens;
    t.pills = true;
    t.rail_bar = false;
    t.slider = SliderStyle::Dot;
    t.main_btn = MainBtn::Glass;
    t.backdrop_light = 0.10;
    t.text_shadow = false;
    t.r_small = 10.0;
    t.r_item = 12.0;
    t.r_float = 22.0;
    t.r_card = 16.0;
    t.r_menu = 20.0;
    t.r_center = 40.0;
    t.r_dialog = 22.0;
    t.r_window = 12.0;
    t.item_h = 36.0;
    t.menu_pad = 8.0;
    t.menu_w = 300.0;
    t.rail_h = 40.0;
    t.switch_w = 44.0;
    t.switch_h = 26.0;
    t.chip = if t.dark { Color::grey(1.0, 0.08) } else { Color::grey(0.0, 0.05) };
    t.settings_dim_min = if t.dark { 0.55 } else { 0.70 };
    t.progress_h = 4.0;
    t.motion = MotionStyle::Springy.motion(1.0);
    t.motion.squish = 0.95;
}

fn photos(t: &mut Theme) {
    apply_lines(t, PHOTOS, t.dark);
    t.layout = Layout::Classic;
    t.use_font(Font::Named(0), 0.0); // Segoe UI
    t.title.size = 28.0;
    t.glass = Glass::Solid;
    t.photo_bar_full = true;
    t.slider = SliderStyle::Ring;
    t.r_small = 4.0;
    t.r_item = 4.0;
    t.r_float = 8.0;
    t.r_card = 4.0;
    t.r_menu = 8.0;
    t.r_center = 8.0;
    t.r_dialog = 8.0;
    t.r_window = 8.0;
    t.motion = MotionStyle::Smooth.motion(1.0);
    t.motion.squish = 1.0;
}

fn clean(t: &mut Theme) {
    apply_lines(t, CLEAN, t.dark);
    t.layout = Layout::Classic;
    t.use_font(Font::Named(0), 0.0);
    t.title.size = 28.0;
    t.title.weight = 400;
    t.glass = Glass::Solid;
    t.bars_float = true;
    t.photo_bar_full = true;
    t.slider = SliderStyle::Ring;
    t.r_small = 6.0;
    t.r_item = 6.0;
    t.r_float = 12.0;
    t.r_card = 8.0;
    t.r_menu = 8.0;
    t.r_center = 40.0;
    t.r_dialog = 12.0;
    t.r_window = 8.0;
    t.motion = MotionStyle::Subtle.motion(1.0);
    t.motion.squish = 1.0;
}

fn midnight(t: &mut Theme) {
    apply_lines(t, MIDNIGHT, t.dark);
    t.layout = Layout::Classic;
    t.use_font(Font::Inter, 0.0);
    t.title.font = Font::Named(0);
    t.title.size = 36.0;
    t.title.weight = 300;
    t.title.tnum = false;
    t.glass = Glass::Solid;
    t.photo_bar_full = true;
    t.slider = SliderStyle::Ring;
    t.r_small = 0.0;
    t.r_item = 0.0;
    t.r_float = 0.0;
    t.r_card = 0.0;
    t.r_menu = 0.0;
    t.r_center = 0.0;
    t.r_dialog = 0.0;
    t.r_window = 0.0;
    t.shadow = Color::grey(0.0, 0.0);
    t.motion = MotionStyle::Calm.motion(1.0);
}

// ------------------------------------------------------------------------------------------------ Custom look

/// A Custom look: a base look and what was changed (1.x's keys and values, kept as text).
#[derive(Clone, Debug, PartialEq)]
pub struct CustomLook {
    pub name: String,
    pub base: LookId,
    /// "Dark.Accent" -> "#000000", "font" -> "Inter", ... in the order read.
    pub values: Vec<(String, String)>,
}

impl Default for CustomLook {
    fn default() -> CustomLook {
        CustomLook { name: fvlang::t("look.myLook").into(), base: LookId::Halo, values: Vec::new() }
    }
}

/// The floating bars' tint from before "Cards and menus" stopped colouring them (`set_color`); not a part of the editor.
const BAR_WAS: &str = "FloatBarWas";

/// The keys a Custom look can hold besides colours.
pub const SHAPE_KEYS: [&str; 10] = ["counts", "font", "titleWeight", "roundness", "bars", "seeThrough", "icons", "motionStyle", "motionSpeed", "barShade"];

impl CustomLook {
    pub fn get(&self, k: &str) -> Option<&str> {
        self.values.iter().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
    }
    pub fn set(&mut self, k: &str, v: Option<String>) {
        match v {
            Some(v) => match self.values.iter_mut().find(|(a, _)| a == k) {
                Some(e) => e.1 = v,
                None => self.values.push((k.to_string(), v)),
            },
            None => self.values.retain(|(a, _)| a != k),
        }
    }
    /// Sets (None: takes away) a colour the way its owner does in the editor: from then on it counts everywhere its name says
    /// (`own`). `mode`: "Dark." or "Light.".
    pub fn set_color(&mut self, mode: &str, part: &str, v: Option<String>) {
        let key = format!("{mode}{part}");
        let mut counts: Vec<String> = self.get("counts").unwrap_or("").split(',').filter(|x| !x.is_empty()).map(|x| x.to_string()).collect();
        let bars_was = format!("{mode}{BAR_WAS}");
        // "Cards and menus" coloured the floating bars too until now: they keep what they had
        if part == "FloatBg" && !counts.contains(&key) {
            if let Some(old) = self.get(&key).map(|x| x.to_string()) {
                self.set(&bars_was, Some(old));
            }
        }
        if v.is_none() && matches!(part, "TopBarBg" | "BottomBarBg") {
            self.set(&bars_was, None);
        }
        counts.retain(|x| *x != key);
        if OWN.iter().any(|o| o.0 == part) && v.is_some() {
            counts.push(key.clone());
            counts.sort();
        }
        self.set("counts", (!counts.is_empty()).then(|| counts.join(",")));
        self.set(&key, v);
    }
    /// A key a Custom look may hold (a known colour part in Dark/Light, or a shape key).
    pub fn known_key(k: &str) -> bool {
        if let Some(p) = k.strip_prefix("Dark.").or_else(|| k.strip_prefix("Light.")) {
            return PARTS.iter().any(|(n, _)| *n == p) || p == BAR_WAS;
        }
        SHAPE_KEYS.contains(&k)
    }
    /// A value that key can take.
    pub fn valid(k: &str, v: &str) -> bool {
        if k.starts_with("Dark.") || k.starts_with("Light.") {
            return parse_color(v).is_some();
        }
        match k {
            "font" => Font::by_name(v).is_some(),
            "titleWeight" => ["Light", "Normal", "SemiBold", "Bold"].contains(&v),
            "roundness" | "motionSpeed" => v.parse::<f32>().map(|x| x.is_finite()).unwrap_or(false),
            "bars" => v == "docked" || v == "floating",
            "seeThrough" => v == "on" || v == "off",
            "barShade" => v == "on",
            "counts" => v.split(',').all(|p| p.strip_prefix("Dark.").or_else(|| p.strip_prefix("Light.")).is_some_and(|p| OWN.iter().any(|o| o.0 == p))),
            "icons" => v == "segoe" || v == "lines",
            "motionStyle" => MotionStyle::from_id(v).is_some(),
            _ => false,
        }
    }

    /// From settings lines (customBase=, customName=, custom.<key>=; 1.x's format).
    pub fn from_settings(s: &crate::settings::Settings) -> Option<CustomLook> {
        let base = s.line("customBase")?;
        let mut c = CustomLook { name: s.line("customName").unwrap_or("My look").chars().take(40).collect(), base: base_of(base), values: Vec::new() };
        for (k, v) in s.lines_with_prefix("custom.") {
            c.values.push((k.to_string(), v.to_string()));
        }
        Some(c)
    }
    /// The settings lines for this look (replacing any older custom lines).
    pub fn to_settings(&self, s: &mut crate::settings::Settings) {
        s.remove_prefix("custom.");
        s.set_line("customBase", self.base.id());
        s.set_line("customName", &self.name.replace(['\r', '\n'], " "));
        let mut v = self.values.clone();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        for (k, val) in v {
            s.set_line(&format!("custom.{k}"), &val);
        }
    }

    /// A .fvlook file's text (1.x's format: header, name, base, then the parts).
    pub fn to_file(&self) -> String {
        let mut out = format!("{LOOK_HEADER}\r\nname={}\r\nbase={}\r\n", self.name.replace(['\r', '\n'], " "), self.base.id());
        let mut v = self.values.clone();
        v.sort_by(|a, b| a.0.cmp(&b.0));
        for (k, val) in v {
            out += &format!("{k}={val}\r\n");
        }
        out
    }
    /// Reads a .fvlook file: the look and how many lines were left out (unknown or invalid). None = not a look file.
    pub fn from_file(text: &str) -> Option<(CustomLook, usize)> {
        let mut lines = text.lines().map(|l| l.trim()).filter(|l| !l.is_empty());
        if lines.next()?.trim_start_matches('\u{feff}') != LOOK_HEADER {
            return None;
        }
        let mut c = CustomLook::default();
        let mut skipped = 0;
        for l in lines {
            let Some((k, v)) = l.split_once('=') else {
                skipped += 1;
                continue;
            };
            let (k, v) = (k.trim(), v.trim());
            match k {
                "name" => c.name = if v.is_empty() { fvlang::t("look.myLook").into() } else { v.chars().take(40).collect() },
                "base" => c.base = base_of(v),
                _ if Self::known_key(k) && Self::valid(k, v) => c.set(k, Some(v.to_string())),
                _ => skipped += 1,
            }
        }
        Some((c, skipped))
    }
}

pub const LOOK_HEADER: &str = "FastViewer look";

/// A base look by id (an unknown one or "Custom": Photos, like 1.x).
pub fn base_of(id: &str) -> LookId {
    match LookId::try_parse(id) {
        Some(LookId::Custom) | None => LookId::Photos,
        Some(l) => l,
    }
}

fn weight_of(v: &str) -> u16 {
    match v {
        "Light" => 300,
        "Normal" => 400,
        "SemiBold" => 600,
        "Bold" => 700,
        _ => 600,
    }
}

/// A Custom look's token set: its base, then the changes.
pub fn custom_theme(c: &CustomLook, o: &Opts) -> Theme {
    let mut t = theme(c.base, o, None);
    let base = t.clone();
    let mode = if t.dark { "Dark." } else { "Light." };
    for p in c.get("counts").unwrap_or("").split(',').filter_map(|p| p.strip_prefix(mode)) {
        t.own |= OWN.iter().find(|o| o.0 == p).map(|o| o.1).unwrap_or(0);
    }
    let mut accent_text_set = false;
    let num = |k: &str| c.get(k).and_then(|v| v.parse::<f32>().ok()).filter(|x| x.is_finite());
    // motion first (the speed applies to whatever style is in use)
    if let Some(m) = c.get("motionStyle").and_then(MotionStyle::from_id) {
        let mode_now = t.motion.mode;
        t.motion = m.motion(1.0);
        t.motion.mode = mode_now;
    }
    if let Some(k) = num("motionSpeed") {
        let k = k.clamp(0.4, 3.0);
        t.motion.fast *= k;
        t.motion.normal *= k;
        t.motion.slow *= k;
        t.motion.speed = k;
    }
    for (k, v) in &c.values {
        if let Some(p) = k.strip_prefix(mode) {
            if let (Some(slot), Some(col)) = (part_mut(&mut t, p), parse_color(v)) {
                *slot = col;
                if p == "AccentText" {
                    accent_text_set = true;
                }
            }
            continue;
        }
        match k.as_str() {
            "font" => {
                if let Some(f) = Font::by_name(v) {
                    let title_k = if t.title.size > 0.0 { t.title.spacing / t.title.size } else { 0.0 };
                    t.use_font(f, title_k);
                }
            }
            "titleWeight" => t.title.weight = weight_of(v),
            "roundness" => {
                if let Some(r) = v.parse::<f32>().ok().filter(|r| r.is_finite()) {
                    set_roundness(&mut t, r);
                }
            }
            "bars" => {
                // Classic looks: floating bars over the picture, or bars at the edges
                t.bars_float = v == "floating";
            }
            "seeThrough" => t.blur_behind = v == "on",
            "barShade" => t.bar_shade = v == "on",
            "icons" => t.lines = v == "lines",
            _ => {}
        }
    }
    // text on the accent picks black or white by itself unless set by hand (1.x)
    if !accent_text_set && c.get(&format!("{mode}Accent")).is_some() {
        t.on_accent = if t.accent.luminance() > 0.35 { Color::grey(0.0, 1.0) } else { Color::grey(1.0, 1.0) };
    }
    t.look = LookId::Custom;
    t.bar_fill = c.get(&format!("{mode}{BAR_WAS}")).and_then(parse_color).unwrap_or(if t.owns(own::FLOAT) { base.surface } else { t.surface });
    derive(&mut t);
    // colours that are set but not drawn here (see `own`)
    for (p, bit) in OWN {
        let bars = bit & (own::TOP | own::BOTTOM) != 0;
        let dead = if bars { t.bars_glass() } else { bit == own::PAGE || t.clear() };
        if dead && !t.owns(bit) {
            let c = if bars && t.layout != Layout::Ink { t.bar_fill } else { part(&base, p).unwrap_or_default() };
            t.unseen.push((p, c));
        }
    }
    keep_switch_knob_visible(&mut t);
    t
}

/// 1.x's Looks.KeepSwitchKnobVisible: the On knob turns black or white when it is under 2.5:1 on the accent.
fn keep_switch_knob_visible(t: &mut Theme) {
    let k = over(t.switch_knob_on, t.accent);
    if contrast(k, over(t.accent, t.window)) < 2.5 {
        t.switch_knob_on = if t.accent.luminance() > 0.35 { Color::grey(0.0, 1.0) } else { Color::grey(1.0, 1.0) };
    }
}

/// Places where text in this look is under the contrast it needs (the editor's readability warning): (what, ratio).
pub fn readability(t: &Theme) -> Vec<(&'static str, f32)> {
    let mut out = Vec::new();
    let bg = |c: Color| over(c, over(t.window, Color::grey(0.5, 1.0)));
    let checks: [(&str, Color, Color, f32); 6] = [
        (fvlang::t("read.cardText"), t.text, bg(t.card), 4.5),
        (fvlang::t("read.cardText2"), t.text2, bg(t.card), 4.5),
        (fvlang::t("read.menus"), t.text, bg(t.flyout), 4.5),
        (fvlang::t("read.videoBar"), t.control_text, bg(t.bar_own(false).unwrap_or(t.bar_fill)), 4.5),
        (fvlang::t("read.accent"), t.on_accent, bg(t.accent), 4.5),
        (fvlang::t("read.dialogs"), t.text, bg(t.dialog), 4.5),
    ];
    for (what, fg, b, need) in checks {
        let r = contrast(over(fg, b), b);
        if r < need {
            out.push((what, r));
        }
    }
    out
}

// ------------------------------------------------------------------------------------------------ palettes

/// Ready colour sets to start a Custom look from (the main colours, dark mode): (name, base, lines).
pub const PALETTES: &[(&str, LookId, &str)] = &[
    ("Graphite", LookId::Clean, "Dark.Accent=#E8E8E8 Dark.WindowBg=#141414 Dark.StageBg=#141414 Dark.CoverBg=#141414 Dark.PageBg=#141414 Dark.CardBg=#1F1F1F Dark.MenuBg=#1F1F1F Dark.TipBg=#1F1F1F Dark.FloatBg=#E61F1F1F Dark.DialogBg=#1F1F1F Dark.TextMain=#EDEDED Dark.ControlText=#EDEDED Dark.ControlHoverText=#FFFFFF Dark.TextSecondary=#A3A3A3 Dark.TextDim=#8F8F8F"),
    ("Paper", LookId::Midnight, "Light.Accent=#1A1A1A Light.WindowBg=#F7F5F2 Light.StageBg=#F7F5F2 Light.CoverBg=#F7F5F2 Light.PageBg=#F7F5F2 Light.CardBg=#FFFFFF Light.MenuBg=#FFFFFF Light.TipBg=#FFFFFF Light.FloatBg=#F2FFFFFF Light.DialogBg=#FFFFFF Light.TextMain=#1A1A1A Light.ControlText=#3A3A3A Light.ControlHoverText=#000000 Light.TextSecondary=#5E5E5E Light.TextDim=#6B6B6B"),
    ("Deep sea", LookId::Halo, "Dark.Accent=#9FD3FF Dark.WindowBg=#070B10 Dark.StageBg=#070B10 Dark.FloatBg=#8F0D1620 Dark.MenuBg=#E60D1620 Dark.CardBg=#140D1620 Dark.TextMain=#EEF4FA Dark.TextSecondary=#A0AFBF"),
    ("Smoke", LookId::Glass, "Dark.Accent=#F2F2F2 Dark.AccentText=#000000 Dark.FloatBg=#6B2C2C2C Dark.MenuBg=#F2202020 Dark.TextMain=#F5F5F5 Dark.TextSecondary=#BDBDBD"),
    ("See-through dark", LookId::Clean, "Dark.WindowBg=#17121212 Dark.StageBg=#17121212 Dark.CoverBg=#17121212 Dark.PageBg=#E6121212 Dark.CardBg=#9E1A1A1A Dark.TopBarBg=#00000000 Dark.BottomBarBg=#00000000 Dark.PanelBg=#00000000"),
];

/// A palette as a Custom look (keeps the name).
pub fn palette_look(i: usize, name: &str) -> Option<CustomLook> {
    let (_, base, lines) = PALETTES.get(i)?;
    let mut c = CustomLook { name: name.into(), base: *base, values: Vec::new() };
    for item in lines.split_whitespace() {
        if let Some((k, v)) = item.split_once('=') {
            c.set(k, Some(v.into()));
        }
    }
    Some(c)
}

/// Self-test (`--test lookfiles`): a 1.x look file carries over exactly, files round-trip, bad lines are left out.
pub fn self_test(fvlook: Option<&str>) -> Vec<String> {
    let mut out = Vec::new();
    let src = fvlook.unwrap_or("FastViewer look\r\nname=Sample\r\nbase=Clean\r\nDark.Accent=#000000\r\nDark.AccentText=#FFFFFF\r\nDark.BottomBarBg=#00000000\r\nDark.CardBg=#8C202020\r\nfont=Inter\r\nicons=lines\r\nmotionStyle=windows\r\nroundness=10\r\ntitleWeight=Bold\r\n");
    match CustomLook::from_file(src) {
        Some((c, skipped)) => {
            out.push(format!("lookfile: name={} base={} values={} skipped={skipped}", c.name, c.base.id(), c.values.len()));
            let back = CustomLook::from_file(&c.to_file()).map(|x| x.0);
            out.push(format!("lookfile: round trip equal: {}", back.as_ref() == Some(&c)));
            let o = Opts { dark: true, accent: Color::hex(0x0078d4), glow: 1, clear: true, frost: 0.0 };
            let t = custom_theme(&c, &o);
            let chk = |name: &str| -> String {
                let want = c.get(&format!("Dark.{name}")).and_then(parse_color);
                let got = part(&t, name);
                format!("{name} {}", match (want, got) {
                    (Some(w), Some(g)) if color_text(w) == color_text(g) => "ok".to_string(),
                    (Some(w), Some(g)) => format!("WRONG want {} got {}", color_text(w), color_text(g)),
                    (None, _) => "(not in file)".into(),
                    _ => "missing".into(),
                })
            };
            let names: Vec<String> = c.values.iter().filter_map(|(k, _)| k.strip_prefix("Dark.")).map(|p| chk(p)).collect();
            out.push(format!("lookfile: colours: {}", names.join(", ")));
            out.push(format!(
                "lookfile: font={} lines={} r_float={} r_small={} title weight={} motion={} layout={:?} bars_float={} see-through={}",
                t.body.font.name(), t.lines, t.r_float, t.r_small, t.title.weight, t.motion.style.name(), t.layout, t.bars_float, t.window.a < 1.0
            ));
            let warn = readability(&t);
            out.push(format!("lookfile: readability warnings: {:?}", warn));
        }
        None => out.push("lookfile: NOT a look file".into()),
    }
    let bad = "FastViewer look\nname=x\nbase=Nope\nDark.Nothing=#fff\nDark.Accent=zzz\nfont=Wingdings\nroundness=7\njunk\n";
    if let Some((c, skipped)) = CustomLook::from_file(bad) {
        out.push(format!("lookfile: bad file: base {} (unknown -> Photos), kept {:?}, skipped {skipped}", c.base.id(), c.values));
    }
    out.push(format!("lookfile: not a look file -> {}", CustomLook::from_file("hello\nname=x").is_none()));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A look from before 29 Dec 2026: its Bars red isn't drawn on Halo until the owner sets it again; "Cards and menus"
    /// leaves the floating bars as they were from then on; undoing each takes the marks away.
    #[test]
    fn colours_count_once_their_owner_sets_them() {
        let mut s = crate::settings::Settings::default();
        for (k, v) in [("customBase", "Glass"), ("customName", "x"), ("custom.Dark.TopBarBg", "#FF0000"), ("custom.Dark.FloatBg", "#40112233")] {
            s.set_line(k, v);
        }
        let mut c = CustomLook::from_settings(&s).unwrap();
        assert!(c.get("counts").is_none());
        c.set_color("Dark.", "TopBarBg", Some("#00FF00".into()));
        assert_eq!(c.get("counts"), Some("Dark.TopBarBg"));
        c.set_color("Dark.", "FloatBg", Some("#FF00FF".into()));
        assert_eq!(c.get("counts"), Some("Dark.FloatBg,Dark.TopBarBg"));
        assert_eq!(c.get("Dark.FloatBarWas"), Some("#40112233"));
        c.to_settings(&mut s);
        assert_eq!(CustomLook::from_settings(&s).unwrap().get("counts"), Some("Dark.FloatBg,Dark.TopBarBg"));
        c.set_color("Dark.", "FloatBg", Some("#000000".into()));
        assert_eq!(c.get("Dark.FloatBarWas"), Some("#40112233"));
        c.set_color("Dark.", "FloatBg", None);
        c.set_color("Dark.", "TopBarBg", None);
        assert!(c.get("counts").is_none() && c.get("Dark.TopBarBg").is_none() && c.get("Dark.FloatBarWas").is_none());
        // Text has no marks: it always counted
        c.set_color("Dark.", "TextMain", Some("#FFFFFF".into()));
        assert!(c.get("counts").is_none());
        for p in NOT_DRAWN.iter().chain(OWN.iter().map(|o| &o.0)) {
            assert!(PARTS.iter().any(|x| x.0 == *p), "{p}");
        }
        assert!(CustomLook::valid("counts", "Dark.TopBarBg,Light.PanelBg") && !CustomLook::valid("counts", "Dark.Nope"));
    }
}
