// Line icons (Halo, Ink): the mockup's 24-unit icons (design/mock.html `I` table), drawn as Direct2D geometry with a
// 1.6 stroke, round caps and joins. Each one stands in for the Segoe glyph the neutral look uses, so the UI code keeps
// asking for glyphs and paint.rs swaps them (`Laid::glyph`). Geometry is built once per icon on the render thread.
use windows::Win32::Graphics::Direct2D::{Common::*, *};
use windows::core::*;
use windows_numerics::Vector2;

/// (Segoe glyph, SVG shapes on a 24 grid; class="f" = filled, the rest stroked).
static TABLE: &[(char, &str)] = &[
    ('\u{E8E5}', r#"<path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2h7a2 2 0 0 1 2 2v7.5a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/>"#), // open
    ('\u{E74D}', r#"<path d="M5 7h14M9.5 7V4.8h5V7M7 7l.9 12.2h8.2L17 7"/>"#), // delete
    ('\u{E8C8}', r#"<rect x="8.5" y="8.5" width="11" height="11" rx="2.2"/><path d="M15.5 8.5V6.7a2.2 2.2 0 0 0-2.2-2.2H6.7a2.2 2.2 0 0 0-2.2 2.2v6.6a2.2 2.2 0 0 0 2.2 2.2h1.8"/>"#), // copy
    ('\u{E7AD}', r#"<path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3"/><path d="M19.5 4v4.5H15"/>"#), // rotate (right)
    // rotate left: the same, mirrored (like 1.x's Glyph.RotateLeft U+F1A0; Segoe has none: drawn as lines in every look)
    ('\u{F1A0}', r#"<path d="M4.5 12a7.5 7.5 0 1 0 2.2-5.3"/><path d="M4.5 4v4.5H9"/>"#), // rotate left
    ('\u{E712}', r#"<circle class="f" cx="6" cy="12" r="1.6"/><circle class="f" cx="12" cy="12" r="1.6"/><circle class="f" cx="18" cy="12" r="1.6"/>"#), // more
    ('\u{E946}', r#"<circle cx="12" cy="12" r="8.5"/><path d="M12 11v5.5"/><circle class="f" cx="12" cy="7.8" r="1.1"/>"#), // info
    ('\u{E921}', r#"<path d="M6 12h12"/>"#), // minimize
    ('\u{E922}', r#"<rect x="6" y="6" width="12" height="12" rx="2"/>"#), // maximize
    ('\u{E923}', r#"<rect x="5.5" y="8.5" width="10" height="10" rx="2"/><path d="M8.5 5.5h8a2 2 0 0 1 2 2v8"/>"#), // restore
    ('\u{E8BB}', r#"<path d="M6.5 6.5l11 11M17.5 6.5l-11 11"/>"#), // close
    ('\u{E768}', r#"<path class="f" d="M8 5.2v13.6c0 .8.9 1.3 1.6.8l10.3-6.8c.6-.4.6-1.3 0-1.7L9.6 4.4C8.9 4 8 4.4 8 5.2z"/>"#), // play
    ('\u{E769}', r#"<rect class="f" x="6.5" y="5" width="4" height="14" rx="1.3"/><rect class="f" x="13.5" y="5" width="4" height="14" rx="1.3"/>"#), // pause
    ('\u{E767}', r#"<path d="M4.5 9.5h3l4.5-4v13l-4.5-4h-3z"/><path d="M15.5 9.2a4 4 0 0 1 0 5.6"/><path d="M18 6.8a7.5 7.5 0 0 1 0 10.4"/>"#), // volume
    ('\u{E740}', r#"<path d="M4.5 9V4.5H9M15 4.5h4.5V9M19.5 15v4.5H15M9 19.5H4.5V15"/>"#), // full screen
    ('\u{E73F}', r#"<path d="M9 4.5V9H4.5M19.5 9H15V4.5M15 19.5V15h4.5M4.5 15H9v4.5"/>"#), // leave full screen (the corners turned inwards)
    ('\u{E74E}', r#"<path d="M5 19.5h14M12 4.5v11M7.5 11l4.5 4.5 4.5-4.5"/>"#), // save
    // settings: a gear (Tabler Icons "settings", MIT; the circle with rays read as brightness)
    ('\u{E713}', r#"<path d="M10.325 4.317c.426-1.756 2.924-1.756 3.35 0a1.724 1.724 0 0 0 2.573 1.066c1.543-.94 3.31.826 2.37 2.37a1.724 1.724 0 0 0 1.065 2.572c1.756.426 1.756 2.924 0 3.35a1.724 1.724 0 0 0-1.066 2.573c.94 1.543-.826 3.31-2.37 2.37a1.724 1.724 0 0 0-2.572 1.065c-.426 1.756-2.924 1.756-3.35 0a1.724 1.724 0 0 0-2.573-1.066c-1.543.94-3.31-.826-2.37-2.37a1.724 1.724 0 0 0-1.065-2.572c-1.756-.426-1.756-2.924 0-3.35a1.724 1.724 0 0 0 1.066-2.573c-.94-1.543.826-3.31 2.37-2.37c1 .608 2.296.07 2.572-1.065z"/><circle cx="12" cy="12" r="3"/>"#), // settings
    // copy file path: a link (Tabler Icons "link", MIT)
    ('\u{E71B}', r#"<path d="M9 15l6-6"/><path d="M11 6l.46-.54a5 5 0 0 1 7.07 7.07L18 13"/><path d="M13 18l-.4.53a5.07 5.07 0 0 1-7.12 0a4.97 4.97 0 0 1 0-7.07L6 11"/>"#), // link
    ('\u{E786}', r#"<rect x="3.5" y="5.5" width="17" height="13" rx="2.5"/><path class="f" d="M10 9.2v5.6c0 .5.5.8.9.5l4.2-2.8c.4-.2.4-.8 0-1l-4.2-2.8c-.4-.3-.9 0-.9.5z"/>"#), // slideshow
    ('\u{E73E}', r#"<path d="M5.5 12.5l4 4 9-9.5"/>"#), // check
    ('\u{E70D}', r#"<path d="M7 10l5 5 5-5"/>"#), // chevron down
    ('\u{E771}', r#"<path d="M14.5 4.5l5 5-7 7-5-5z"/><path d="M7.5 11.5c-2 0-3 1.5-3 3.5 0 1.5-.5 3-1 4.5 3 0 7-1 7-5"/>"#), // appearance (brush)
    ('\u{E8B0}', r#"<path d="M6.5 4.5l11.5 7-5.2 1.2-2.6 5z"/>"#), // buttons (pointer)
    ('\u{E765}', r#"<rect x="2.5" y="6.5" width="19" height="11" rx="2.5"/><path d="M6 10h.01M9.5 10h.01M13 10h.01M16.5 10h.01M8 14h8"/>"#), // keys
    ('\u{E962}', r#"<rect x="6.5" y="3.5" width="11" height="17" rx="5.5"/><path d="M12 7v3"/>"#), // mouse
    ('\u{E945}', r#"<path d="M13 3.5L5.5 13.5H12l-1 7 7.5-10H12z"/>"#), // speed (bolt)
    // 1b: the viewer's icons (mockup `I` table)
    ('\u{E944}', r#"<rect x="3.5" y="5" width="17" height="14" rx="2.5"/><rect x="11.5" y="11.5" width="6.5" height="5" rx="1.2"/>"#), // mini player
    ('\u{E8A9}', r#"<rect x="4.5" y="4.5" width="6" height="6" rx="1.5"/><rect x="13.5" y="4.5" width="6" height="6" rx="1.5"/><rect x="4.5" y="13.5" width="6" height="6" rx="1.5"/><rect x="13.5" y="13.5" width="6" height="6" rx="1.5"/>"#), // all files (grid)
    ('\u{E76B}', r#"<path d="M14.5 5.5L8 12l6.5 6.5"/>"#), // previous (chevron left)
    ('\u{E76C}', r#"<path d="M9.5 5.5L16 12l-6.5 6.5"/>"#), // next (chevron right)
    ('\u{E8A3}', r#"<path d="M12 6v12M6 12h12"/>"#), // zoom in
    ('\u{E71F}', r#"<path d="M6 12h12"/>"#), // zoom out
    ('\u{E9A6}', r#"<rect x="4" y="6" width="16" height="12" rx="2"/><path d="M8 10v4M16 10v4"/>"#), // fit
    // open with: a box with an arrow out (in another app); the chain link is Copy file path's
    ('\u{E8A7}', r#"<path d="M12 6H6.5a2 2 0 0 0-2 2v9.5a2 2 0 0 0 2 2H16a2 2 0 0 0 2-2V12"/><path d="M11 13l8.5-8.5"/><path d="M14.5 4.5h5v5"/>"#), // open with
    ('\u{E838}', r#"<path d="M3.5 7.5a2 2 0 0 1 2-2h4l2 2h7a2 2 0 0 1 2 2v7.5a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/><path d="M3.5 10h17"/>"#), // show in folder
    ('\u{E714}', r#"<rect x="3.5" y="5" width="17" height="14" rx="2.5"/><path d="M8 5v14M16 5v14M3.5 9.5H8M3.5 14.5H8M16 9.5h4.5M16 14.5h4.5"/>"#), // video
    ('\u{E8EE}', r#"<path d="M5 11V9.5A3.5 3.5 0 0 1 8.5 6H18"/><path d="M15.5 3.5L18 6l-2.5 2.5"/><path d="M19 13v1.5a3.5 3.5 0 0 1-3.5 3.5H6"/><path d="M8.5 20.5L6 18l2.5-2.5"/>"#), // repeat
    // skip back / forward, drawn like a pro icon set (SF's gobackward / goforward): one exact arc (radius 8.5 round
    // the centre, 1.31.1's proportions so the seconds have room) from the top round to ~10 / 2 o'clock, and a solid
    // arrowhead at the top pointing along it, its corners softened by the same stroke; it covers the arc's start, so
    // the join is clean. The number sits in the middle (paint.rs).
    ('\u{E892}', r#"<path d="M12 3.5A8.5 8.5 0 1 1 5.04 7.13"/><path class="f" d="M9.4 3.5L12.6 1.6V5.4Z"/><path d="M9.4 3.5L12.6 1.6V5.4Z"/>"#), // skip back
    ('\u{E893}', r#"<path d="M12 3.5A8.5 8.5 0 1 0 18.96 7.13"/><path class="f" d="M14.6 3.5L11.4 1.6V5.4Z"/><path d="M14.6 3.5L11.4 1.6V5.4Z"/>"#), // skip forward
    ('\u{E718}', r#"<path d="M9 4.5h6l-1 5 3 3H7l3-3zM12 12.5v7"/>"#), // keep on top (pin)
    ('\u{E721}', r#"<circle cx="11" cy="11" r="6"/><path d="M15.5 15.5l4 4"/>"#), // search
    ('\u{E7F9}', r#"<rect x="3.5" y="5" width="17" height="14" rx="2.5"/><path d="M3.5 15.5l5-4.5 4 3.5 3-2.5 5 4"/><circle cx="15.5" cy="9" r="1.4"/>"#), // picture (desktop background)
    ('\u{EC4F}', r#"<path d="M9 17.5V6l10-2v11.5"/><circle cx="6.5" cy="17.5" r="2.5"/><circle cx="16.5" cy="15.5" r="2.5"/>"#), // music
    // phase 3: Settings pages and the Custom look editor (Tabler Icons shapes, MIT)
    ('\u{E790}', r#"<path d="M12 21a9 9 0 0 1 0-18c4.97 0 9 3.58 9 8c0 1.06-.47 2.08-1.32 2.83c-.84.75-1.99 1.17-3.18 1.17h-2.5a2 2 0 0 0-1 3.75a1.3 1.3 0 0 1-1 2.25"/><circle class="f" cx="7.5" cy="10.5" r="1.1"/><circle class="f" cx="12" cy="7.5" r="1.1"/><circle class="f" cx="16.5" cy="10.5" r="1.1"/>"#), // custom look (palette)
    ('\u{EF3C}', r#"<path d="M11 7l6 6"/><path d="M4 16l11.7-11.7a1 1 0 0 1 1.4 0l2.6 2.6a1 1 0 0 1 0 1.4L8 20H4z"/>"#), // eyedropper
    ('\u{E7A7}', r#"<path d="M9 14l-4-4 4-4"/><path d="M5 10h11a4 4 0 1 1 0 8h-1"/>"#), // undo
    // phase 4d: About's stats (a small bar chart) and the health log (a heart with a pulse line), Tabler shapes (MIT)
    ('\u{E9D2}', r#"<path d="M4.5 19.5h15"/><path d="M7 16v-4M12 16V7M17 16v-6.5"/>"#), // your stats
    ('\u{E95E}', r#"<path d="M19.5 12.6L12 20l-7.5-7.4A4.6 4.6 0 0 1 12 6.6a4.6 4.6 0 0 1 7.5 6z"/><path d="M5.5 12.5h3l1.5-2 2.5 4 1.5-2h4"/>"#), // health log
    ('\u{E7A6}', r#"<path d="M15 14l4-4-4-4"/><path d="M19 10H8a4 4 0 1 0 0 8h1"/>"#), // redo
    ('\u{EDE1}', r#"<path d="M12 15V4.5M7.5 9L12 4.5 16.5 9M5 19.5h14"/>"#), // export (share)
    ('\u{E896}', r#"<path d="M12 4.5V15M7.5 10.5L12 15l4.5-4.5M5 19.5h14"/>"#), // import
    ('\u{E72C}', r#"<path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3"/><path d="M19.5 4v4.5H15"/>"#), // start over (refresh)
    // phase 3 chat 2: Halo's Settings row icons (Tabler Icons shapes, MIT)
    ('\u{E793}', r#"<circle cx="12" cy="12" r="8"/><path class="f" d="M12 4a8 8 0 0 1 0 16z"/>"#), // dark or light (half circle)
    ('\u{E774}', r#"<circle cx="12" cy="12" r="8"/><path d="M4 12h16M12 4c-2.4 2.2-3.5 5-3.5 8s1.1 5.8 3.5 8M12 4c2.4 2.2 3.5 5 3.5 8s-1.1 5.8-3.5 8"/>"#), // language (globe)
    ('\u{E706}', r#"<circle cx="12" cy="12" r="3.5"/><path d="M12 3.5v1.5M12 19v1.5M3.5 12H5M19 12h1.5M6 6l1.1 1.1M16.9 16.9L18 18M6 18l1.1-1.1M16.9 7.1L18 6"/>"#), // glow (sun)
    ('\u{E81E}', r#"<path d="M12 4.5l8 4-8 4-8-4z"/><path d="M4 12.5l8 4 8-4"/><path d="M4 16.5l8 4 8-4"/>"#), // bars over the picture (layers)
    ('\u{E916}', r#"<circle cx="12" cy="13" r="7"/><path d="M12 9.5V13l2.5 1.5M10 3.5h4M12 3.5V6"/>"#), // timer (hide controls, counter)
    ('\u{E72B}', r#"<path d="M19 12H5M11 6l-6 6 6 6"/>"#), // back
    ('\u{E70E}', r#"<path d="M7 14l5-5 5 5"/>"#), // chevron up
    ('\u{E8B1}', r#"<path d="M4 7h3.5c5 0 5 10 10 10H20M17 14l3 3-3 3M4 17h3.5c1.6 0 2.7-1 3.6-2.4M14 9.4C14.9 8 16 7 17.5 7H20M17 4l3 3-3 3"/>"#), // shuffle
    ('\u{E8CB}', r#"<path d="M7 5v14M4 8l3-3 3 3M17 19V5M14 16l3 3 3-3"/>"#), // order (sort)
    ('\u{E71C}', r#"<path d="M4.5 5.5h15l-6 7v5.5l-3 1.5v-7z"/>"#), // show (filter)
    ('\u{E81C}', r#"<path d="M12 8v4l2.5 2.5"/><path d="M4.1 13a8 8 0 1 0 .5-4"/><path d="M4 4.5V9h4.5"/>"#), // continue where you left off (history)
    ('\u{E7E8}', r#"<path d="M12 4v7"/><path d="M7.5 6.8a7 7 0 1 0 9 0"/>"#), // stay ready (power)
    ('\u{E737}', r#"<rect x="3.5" y="5" width="17" height="14" rx="2.5"/><path d="M3.5 9h17"/>"#), // a window (fade in new windows)
    ('\u{E76F}', r#"<path d="M3.5 16.5h17"/><circle class="f" cx="10" cy="16.5" r="2"/><path d="M5 8.5h7"/>"#), // position line
    ('\u{E8D2}', r#"<path d="M3.5 18.5L8.5 5.5l5 13M5.4 14h6.2M20 12v6.5"/><circle cx="17.5" cy="15.3" r="2.5"/>"#), // font
    // 30 Nov 2026: every Settings row its own icon (before: seven Keyboard rows shared the skip circle, three shared
    // the timer, a dash stood for "Let go of pictures..."). These have no Segoe glyph: codes U+F1A1.. are drawn as
    // lines in every look (paint.rs `always_lines`). `--test seticons` checks that no page shows one icon twice.
    ('\u{F1A1}', r#"<path d="M6.5 5.5v13M17.5 5.5L11 12l6.5 6.5"/>"#), // first file
    ('\u{F1A2}', r#"<path d="M17.5 5.5v13M6.5 5.5L13 12l-6.5 6.5"/>"#), // last file
    ('\u{F1A3}', r#"<path d="M12 6l-6 6 6 6M19 6l-6 6 6 6"/>"#), // back 5 seconds
    ('\u{F1A4}', r#"<path d="M12 6l6 6-6 6M5 6l6 6-6 6"/>"#), // forward 5 seconds
    ('\u{F1A5}', r#"<rect x="10.5" y="6" width="9.5" height="12" rx="2"/><path d="M7 8l-3.5 4L7 16"/>"#), // previous frame
    ('\u{F1A6}', r#"<rect x="4" y="6" width="9.5" height="12" rx="2"/><path d="M17 8l3.5 4L17 16"/>"#), // next frame
    ('\u{F1F8}', r#"<path d="M7 8l-3.5 4L7 16"/><path d="M11 9.5h9M11 14.5h6"/>"#), // previous subtitle line
    ('\u{F1F9}', r#"<path d="M17 8l3.5 4L17 16"/><path d="M4 9.5h9M7 14.5h6"/>"#), // next subtitle line
    ('\u{F1A7}', r#"<path d="M8.5 5H5v14h3.5M10.5 12H19M16 9l3 3-3 3"/>"#), // loop from here (A)
    ('\u{F1A8}', r#"<path d="M15.5 5H19v14h-3.5M5 12h8.5M10.5 9l3 3-3 3"/>"#), // loop until here (B)
    ('\u{F1A9}', r#"<path d="M7.5 5h-3v14h3M16.5 5h3v14h-3M9.8 9.8l4.4 4.4M14.2 9.8l-4.4 4.4"/>"#), // stop the A-B loop
    ('\u{F1AA}', r#"<path d="M4.5 12h10M11 8l4 4-4 4M19 5.5v13"/>"#), // when a video ends
    ('\u{F1AB}', r#"<path d="M3.5 9.5h3l4.5-4v13l-4.5-4h-3z"/><path d="M15 12h6M18 9v6"/>"#), // volume up
    ('\u{F1AC}', r#"<path d="M3.5 9.5h3l4.5-4v13l-4.5-4h-3z"/><path d="M15 12h6"/>"#), // volume down
    ('\u{F1AD}', r#"<path d="M3.5 9.5h3l4.5-4v13l-4.5-4h-3z"/><path d="M15.5 9.5l5 5M20.5 9.5l-5 5"/>"#), // mute
    ('\u{F1AE}', r#"<path d="M4 7.5h16M7 11v6.5M12 11v6.5M17 11v6.5"/>"#), // even out volume
    ('\u{F1AF}', r#"<path d="M4.6 16.5a8 8 0 1 1 14.8 0"/><circle class="f" cx="12" cy="14.5" r="1.4"/><path d="M12 14.5L8 9.5"/>"#), // slower
    ('\u{F1B0}', r#"<path d="M4.6 16.5a8 8 0 1 1 14.8 0"/><circle class="f" cx="12" cy="14.5" r="1.4"/><path d="M12 14.5l4-5"/>"#), // faster
    ('\u{F1B1}', r#"<path d="M4.6 16.5a8 8 0 1 1 14.8 0"/><circle class="f" cx="12" cy="14.5" r="1.4"/><path d="M12 14.5V8"/>"#), // normal speed
    ('\u{F1B2}', r#"<path d="M5 19v-7M10 19V5M15 19v-5M20 19V9"/>"#), // playback stats
    ('\u{F1B3}', r#"<rect x="3.5" y="4.5" width="17" height="8" rx="2"/><rect x="3.5" y="15" width="4.5" height="4.5" rx="1.2"/><rect x="9.75" y="15" width="4.5" height="4.5" rx="1.2"/><rect x="16" y="15" width="4.5" height="4.5" rx="1.2"/>"#), // thumbnail strip
    ('\u{F1B4}', r#"<rect x="8.5" y="8.5" width="11" height="11" rx="2.2"/><path d="M15.5 8.5V6.7a2.2 2.2 0 0 0-2.2-2.2H6.7a2.2 2.2 0 0 0-2.2 2.2v6.6a2.2 2.2 0 0 0 2.2 2.2h1.8"/><path class="f" d="M12.4 11.4v5.2l4.3-2.6z"/>"#), // copy frame
    ('\u{F1B5}', r#"<path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3M19.5 4v4.5H15M12 8.5v6M9.5 12.2l2.5 2.5 2.5-2.5"/>"#), // save turns into the file
    ('\u{F1B6}', r#"<path d="M6.5 8.5l2-1.5v10M15.5 8.5l2-1.5v10"/><circle class="f" cx="12" cy="10.3" r="1"/><circle class="f" cx="12" cy="14.7" r="1"/>"#), // actual size (1:1)
    ('\u{F1B7}', r#"<rect x="3.5" y="5" width="17" height="14" rx="2.5"/><path d="M12 9v6M9 12h6"/>"#), // new window
    ('\u{F1B8}', r#"<rect x="3.5" y="5" width="17" height="14" rx="2.5"/><path d="M7 15.5h10M9 12.5h6M10.5 9.5h3"/>"#), // soft shade behind bars
    ('\u{F1B9}', r#"<rect x="3.5" y="5" width="17" height="14" rx="2.5"/><rect x="7" y="12.8" width="10" height="3.4" rx="1.7"/>"#), // bars (floating or at the edges)
    ('\u{F1BA}', r#"<path d="M9.5 5L8 19M16 5l-1.5 14M5 9.5h14.5M4.5 14.5H19"/>"#), // time and photo counter
    ('\u{F1BB}', r#"<circle cx="16" cy="12" r="4.5"/><path d="M3.5 8.5h6M2.5 12h6.5M3.5 15.5h6"/>"#), // animations
    ('\u{F1BC}', r#"<path d="M5 5.5v13M19 16.5v-2a4 4 0 0 0-4-4H9M12 7.5l-3 3 3 3"/>"#), // back to the start after the last file
    ('\u{F1BD}', r#"<circle cx="12" cy="12" r="8.5"/><path d="M9.6 9.6a2.5 2.5 0 1 1 3.6 2.2c-.8.5-1.2 1-1.2 1.9"/><circle class="f" cx="12" cy="16.6" r="1"/>"#), // ask before deleting
    ('\u{F1BE}', r#"<circle cx="11" cy="11" r="6"/><path d="M15.5 15.5l4 4M11 8.5v5M8.5 11h5"/>"#), // mouse wheel zooms
    ('\u{F1BF}', r#"<rect x="3.5" y="5" width="17" height="14" rx="2.5"/><rect x="9" y="9.5" width="6" height="5" rx="1.2"/>"#), // small photos at actual size
    ('\u{F1C0}', r#"<circle cx="12" cy="12" r="8.5"/><path class="f" d="M10.2 8.6v6.8c0 .5.5.8.9.5l5-3.4c.4-.2.4-.8 0-1l-5-3.4c-.4-.3-.9 0-.9.5z"/>"#), // play at once
    ('\u{F1C1}', r#"<rect x="3.5" y="5" width="17" height="14" rx="2.5"/><path d="M8 10.8h1.8l2.7-2.3v7l-2.7-2.3H8z"/><path d="M15 10.2a2.6 2.6 0 0 1 0 3.6"/>"#), // volume button in the mini player
    ('\u{F1C2}', r#"<path d="M9 9.5l10 6-4.5 1-2.2 4.2z"/><path d="M4.5 5l1.7 1.7M9 3.5v2.4M3 9.5h2.4"/>"#), // double-click
    ('\u{F1C3}', r#"<path d="M12 4v16M8.5 7.5L12 4l3.5 3.5M8.5 16.5L12 20l3.5-3.5"/>"#), // mouse wheel
    ('\u{F1C4}', r#"<path d="M5 12h14M13 6l6 6-6 6"/>"#), // forward
    ('\u{F1C5}', r#"<rect x="6.5" y="3.5" width="11" height="17" rx="5.5"/><path d="M12 3.5v7M6.5 10.5h11"/><path class="f" d="M7.6 9.4V9a4.4 4.4 0 0 1 3.3-4.3v4.7z"/>"#), // click a video
    ('\u{F1C6}', r#"<path d="M5.5 5h13a2 2 0 0 1 2 2v7a2 2 0 0 1-2 2H13l-3.5 3.5V16h-4a2 2 0 0 1-2-2V7a2 2 0 0 1 2-2z"/><path d="M8 9h8M8 12h5"/>"#), // tips
    ('\u{F1C7}', r#"<rect x="3" y="8" width="18" height="8" rx="4"/><circle class="f" cx="8" cy="12" r="1.2"/><circle class="f" cx="12" cy="12" r="1.2"/><circle class="f" cx="16" cy="12" r="1.2"/>"#), // buttons on the bars
    ('\u{F1C8}', r#"<path d="M4 7.5h8M4 12h11M4 16.5h8M16.5 8.5l4 3.5-4 3.5"/>"#), // load ahead
    ('\u{F1C9}', r#"<rect x="4.5" y="4" width="15" height="10.5" rx="2"/><path d="M4.5 12l3.8-3.2 3 2.4 2.4-1.9 5.8 4.7"/><path d="M8 19.5h8"/>"#), // let go of pictures in minimized windows
    ('\u{F1CB}', r#"<path d="M7.5 5h5.5a3.4 3.4 0 0 1 0 6.8H7.5zM7.5 11.8h6.5a3.6 3.6 0 0 1 0 7.2H7.5z"/>"#), // page title weight
    ('\u{F1CC}', r#"<path d="M5 19.5V12a7 7 0 0 1 7-7h7.5"/>"#), // corner roundness
    ('\u{F1CD}', r#"<rect x="3.5" y="5" width="17" height="14" rx="2.5"/><path d="M8.5 15.5l7-7M5.5 13l4.5-4.5M14 15.5l4.5-4.5"/>"#), // see-through window
    ('\u{F1CE}', r#"<circle cx="12" cy="13" r="7"/><path d="M12 13l3-3.5M10 3.5h4M18.2 6.3l1.3 1.3"/>"#), // animation speed
    ('\u{F1CF}', r#"<circle cx="9" cy="12" r="5.5"/><circle cx="15" cy="12" r="5.5"/>"#), // colours for dark / light
    ('\u{F1D0}', r#"<path d="M3.5 17c3 0 4-10 8.5-10s5.500 10 8.500 10"/>"#), // motion style
    ('\u{F1D1}', r#"<path d="M4.5 12a7.5 7.5 0 1 0 2.2-5.3"/><path d="M4.5 4v4.500H9"/><path d="M12 9v3.500l2 1.500"/>"#), // reset
    ('\u{F1D2}', r#"<rect x="5" y="3.5" width="14" height="17" rx="2.5"/><path d="M8.5 8.500h7M8.5 12h7M8.5 15.500h4"/>"#), // file info (keys)
    ('\u{F1D3}', r#"<path d="M12 4.5c3 3.6 5.5 6.300 5.5 9.200a5.5 5.5 0 0 1-11 0c0-2.900 2.5-5.600 5.5-9.200z"/>"#), // accent colour (a drop)
    ('\u{F1D4}', r#"<rect x="4" y="6" width="16" height="12" rx="3"/><path d="M7.5 10.500h5M7.5 13.500h9"/>"#), // cards and menus
    ('\u{F1D5}', r#"<path d="M6 6.500h12M12 6.500v12"/>"#), // text
    ('\u{F1D6}', r#"<path d="M4.500 8h9M9 8v9.500M15.500 13h5M18 13v4.500"/>"#), // secondary text
    ('\u{F1D7}', r#"<rect x="3.500" y="5" width="17" height="14" rx="2.500"/><rect class="f" x="8" y="9" width="8" height="6" rx="1.200"/>"#), // background (behind the picture)
    ('\u{F1D8}', r#"<rect x="3.500" y="5" width="17" height="14" rx="2.500"/><path d="M9 5v14M12 9.500h5.500M12 13h5.500"/>"#), // pages
    ('\u{F1D9}', r#"<path d="M3.500 12h17"/><circle class="f" cx="14" cy="12" r="2.200"/><path d="M6 7.500v9"/>"#), // zoom slider
    ('\u{F1DA}', r#"<path d="M4 12h16M4 8.500v7M20 8.500v7"/>"#), // video length
    ('\u{F1DB}', r#"<path d="M3.500 10h2.500l3.500-3v10l-3.500-3H3.500z"/><path d="M13 8h7.500M13 12h7.500M13 16h7.500"/>"#), // sound tracks
    ('\u{F1DC}', r#"<rect x="3.500" y="5" width="17" height="14" rx="2.500"/><path d="M10.500 9.500v5l4-2.500z"/>"#), // play button in the middle
    ('\u{F1DD}', r#"<rect x="3.500" y="5" width="17" height="14" rx="2.500"/><path class="f" d="M12 5h6a2.500 2.500 0 0 1 2.500 2.500v9A2.500 2.500 0 0 1 18 19h-6z"/>"#), // dim the video
    ('\u{F1DE}', r#"<path d="M8 6.500v11M13 6.500v11"/><path d="M16 15.500l4.500 4.500M20.500 15.500L16 20"/>"#), // hide controls when paused
    // phase 4b: the editor's actions (Tabler Icons shapes, MIT)
    ('\u{E8C6}', r#"<circle cx="6.5" cy="7" r="2.8"/><circle cx="6.5" cy="17" r="2.8"/><path d="M8.6 8.8L19.5 18.5M8.6 15.2L19.5 5.5"/>"#), // trim (scissors)
    ('\u{E7A8}', r#"<path d="M8 4.5v10a1.5 1.5 0 0 0 1.5 1.5h10"/><path d="M4.5 8h10a1.5 1.5 0 0 1 1.5 1.5v10"/>"#), // crop
    ('\u{E722}', r#"<path d="M5.5 7.5h1.5a2 2 0 0 0 2-2a1 1 0 0 1 1-1h4a1 1 0 0 1 1 1a2 2 0 0 0 2 2h1.5a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2v-8a2 2 0 0 1 2-2"/><circle cx="12" cy="13" r="3"/>"#), // save a frame (camera)
    ('\u{E895}', r#"<rect x="3.5" y="5" width="17" height="14" rx="2.5"/><path d="M8.5 12.2l2.4 2.4 4.6-5"/>"#), // make compatible copy (a video that plays: check)
    ('\u{E8AB}', r#"<path d="M4.5 9h15l-4-4"/><path d="M19.5 15h-15l4 4"/>"#), // convert (exchange)
    // round 3 (6 Dec 2026: all icons should have the same stroke weight and visual size): every glyph 2.0
    // still drew from the Segoe font (thinner, another size) now has its line icon (tests\icons\sheet.html compares)
    ('\u{E711}', r#"<path d="M6.5 6.5l11 11M17.5 6.5l-11 11"/>"#), // cancel (as close)
    ('\u{E74F}', r#"<path d="M3.5 9.5h3l4.5-4v13l-4.5-4h-3z"/><path d="M15.5 9.5l5 5M20.5 9.5l-5 5"/>"#), // mute / without sound
    ('\u{E7B8}', r#"<path d="M18 10h-4V6M20 4l-6 6M6 14h4v4M10 14l-6 6"/>"#), // smaller file
    ('\u{E7BA}', r#"<path d="M12 9.5v4"/><path d="M10.4 4.4L3.2 17a1.9 1.9 0 0 0 1.6 2.9h14.4a1.9 1.9 0 0 0 1.6-2.9L13.6 4.4a1.9 1.9 0 0 0-3.2 0z"/><circle class="f" cx="12" cy="16.6" r="1"/>"#), // something went wrong
    // phase 4d: Settings > Default app, Updates and About (Tabler Icons shapes, MIT)
    ('\u{F1E3}', r#"<path d="M19.5 12.6L12 20l-7.5-7.4A4.8 4.8 0 1 1 12 6.3a4.8 4.8 0 1 1 7.5 6.3"/>"#), // credits (heart)
    ('\u{F1E4}', r#"<path d="M14 3.5v4a1 1 0 0 0 1 1h4"/><path d="M17 20.5H7a2 2 0 0 1-2-2v-13a2 2 0 0 1 2-2h7l5 5v10a2 2 0 0 1-2 2z"/><path d="M9 13h6"/><path d="M9 16.5h6"/>"#), // file types
    ('\u{F1E6}', r#"<path d="M16.5 5v14"/><path d="M16.500 5h-5a4 4 0 0 0 0 8h5"/><path d="M12 13l-4.5 6"/>"#), // Russian words (the letter Ya)
    ('\u{F1E7}', r#"<path d="M6 19l6-14 6 14"/><path d="M8.2 14h7.6"/>"#), // English words (the letter A)
    ('\u{F1E8}', r#"<path d="M8 16.500H6.500a2 2 0 0 1-2-2v-8a2 2 0 0 1 2-2h11a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H12l-4 3.500z"/><path d="M8.500 8.500h7M8.500 12.500h4"/>"#), // the whole line (a line spoken)
    ('\u{F1E5}', r#"<path d="M12 4v11"/><path d="M7.5 10.5L12 15l4.5-4.5"/><path d="M5 19.5h14"/>"#), // updates (download)
    ('\u{E738}', r#"<path d="M6 12h12"/>"#), // remove
    ('\u{E71A}', r#"<rect x="3.5" y="5" width="17" height="14" rx="2.5"/><rect class="f" x="9.5" y="9.5" width="5" height="5" rx="1"/>"#), // stop slideshow
    ('\u{E734}', r#"<path d="M12 3.9l2.5 5.1 5.6.8-4.05 3.95.95 5.6L12 16.7l-5 2.65.95-5.6L3.9 9.8l5.6-.8z"/>"#), // save a word (star)
    ('\u{E735}', r#"<path class="f" d="M12 3.9l2.5 5.1 5.6.8-4.05 3.95.95 5.6L12 16.7l-5 2.65.95-5.6L3.9 9.8l5.6-.8z"/><path d="M12 3.9l2.5 5.1 5.6.8-4.05 3.95.95 5.6L12 16.7l-5 2.65.95-5.6L3.9 9.8l5.6-.8z"/>"#), // saved (filled star)
    ('\u{E82D}', r#"<path d="M12 6.8C10.3 5.6 8 5 4 5v12.6c4 0 6.3.6 8 1.9 1.7-1.3 4-1.9 8-1.9V5c-4 0-6.3.6-8 1.8z"/><path d="M12 6.8v12.7"/>"#), // my words, the dictionary (an open book)
    ('\u{E70F}', r#"<path d="M4.5 19.5h4l10-10a2.8 2.8 0 0 0-4-4l-10 10z"/><path d="M13.5 7l3.5 3.5"/>"#), // edit (subtitles)
    ('\u{E720}', r#"<rect x="9" y="3.5" width="6" height="10.5" rx="3"/><path d="M5.5 11a6.5 6.5 0 0 0 13 0M12 17.5v3"/>"#), // make captions (microphone)
    ('\u{E7F0}', r#"<rect x="3.5" y="5" width="17" height="14" rx="2.5"/><path d="M10.5 10.2a2 2 0 1 0 0 3.6M16.5 10.2a2 2 0 1 0 0 3.6"/>"#), // subtitles (CC)
    ('\u{E792}', r#"<rect x="3.5" y="5" width="17" height="14" rx="2.5"/><path d="M7 15h10M9 11.5h6"/>"#), // a copy with captions
    ('\u{E8D6}', r#"<path d="M9 17.5V6l10-2v11.5"/><circle cx="6.5" cy="17.5" r="2.5"/><circle cx="16.5" cy="15.5" r="2.5"/>"#), // music (cover)
    ('\u{EC4A}', r#"<path d="M3 12c1.5-3.5 3.5-3.5 4.5 0s3 3.5 4.5 0 3-3.5 4.5 0 3 3.5 4.5 0"/>"#), // make smoother
    // Send to Discord = shrink to fit: four arrows pointing in (round 4, 6 Dec 2026: no Discord
    // logo, a compress icon instead); Make GIF = a loop round a play triangle (the word beside it read GIF twice: was the
    // letters). No Segoe glyph for either, so U+F1E0 / U+F1E1 are drawn as lines in every look (paint.rs `always_lines`)
    ('\u{F1E0}', r#"<path d="M4 4l5 5M9 5v4H5M20 4l-5 5M15 5v4h4M4 20l5-5M9 19v-4H5M20 20l-5-5M15 19v-4h4"/>"#), // send to Discord (shrink to fit)
    ('\u{F1E1}', r#"<path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3"/><path d="M19.5 4v4.5H15"/><path class="f" d="M10.2 9.4v5.2c0 .5.5.8.9.5l3.8-2.6c.4-.2.4-.8 0-1l-3.8-2.6c-.4-.3-.9 0-.9.5z"/>"#), // GIF (a loop round play)
    // the subtitle editor (phase 4c chat 2): Add line here, Merge with next (two lines joining into one; no Segoe
    // glyph: drawn as lines in every look)
    ('\u{E710}', r#"<path d="M12 5.5v13M5.5 12h13"/>"#), // add
    ('\u{F1E2}', r#"<path d="M4.5 6.5h5l4.5 5.5h5.5"/><path d="M4.5 17.5h5l4.5-5.5"/><path d="M17 9.5l2.5 2.5-2.5 2.5"/>"#), // merge
];

/// The pause sign's place in the table (drawn out of whole pixels: gfx.rs `Cmd::Icon`).
pub fn is_pause(idx: u16) -> bool {
    static I: std::sync::OnceLock<Option<u16>> = std::sync::OnceLock::new();
    *I.get_or_init(|| index('\u{E769}')) == Some(idx)
}
/// The play sign's place in the table (its upright edge is set on a whole pixel).
pub fn is_play(idx: u16) -> bool {
    static I: std::sync::OnceLock<Option<u16>> = std::sync::OnceLock::new();
    *I.get_or_init(|| index('\u{E768}')) == Some(idx)
}

/// The line icon standing in for a Segoe glyph, if there is one.
pub fn index(g: char) -> Option<u16> {
    TABLE.iter().position(|(c, _)| *c == g).map(|i| i as u16)
}

/// Builds one icon's shapes: (geometry, filled?).
pub fn build(f: &ID2D1Factory, idx: u16) -> Vec<(ID2D1Geometry, bool)> {
    let mut out = Vec::new();
    let Some((_, svg)) = TABLE.get(idx as usize) else { return out };
    for el in svg.split('<').filter(|s| !s.trim().is_empty()) {
        let tag = el.split_whitespace().next().unwrap_or("");
        let filled = attr(el, "class") == Some("f");
        let num = |n: &str| attr(el, n).and_then(|v| v.parse::<f32>().ok()).unwrap_or(0.0);
        let g: Option<ID2D1Geometry> = unsafe {
            match tag {
                "path" => attr(el, "d").and_then(|d| path(f, d, filled).ok()).map(|p| p.into()),
                "rect" => {
                    let (x, y, w, h, r) = (num("x"), num("y"), num("width"), num("height"), num("rx"));
                    let rr = D2D1_ROUNDED_RECT { rect: D2D_RECT_F { left: x, top: y, right: x + w, bottom: y + h }, radiusX: r, radiusY: r };
                    f.CreateRoundedRectangleGeometry(&rr).ok().map(|g| g.into())
                }
                "circle" => {
                    let e = D2D1_ELLIPSE { point: Vector2 { X: num("cx"), Y: num("cy") }, radiusX: num("r"), radiusY: num("r") };
                    f.CreateEllipseGeometry(&e).ok().map(|g| g.into())
                }
                _ => None, // <text> (the "10" in skip buttons) comes later with the real buttons
            }
        };
        if let Some(g) = g {
            out.push((g, filled));
        }
    }
    out
}

fn attr<'a>(el: &'a str, name: &str) -> Option<&'a str> {
    let key = format!(" {name}=\"");
    let i = el.find(&key)? + key.len();
    let j = el[i..].find('"')?;
    Some(&el[i..i + j])
}

/// SVG path data -> path geometry (M L H V C S Q A Z, absolute and relative).
fn path(f: &ID2D1Factory, d: &str, filled: bool) -> Result<ID2D1PathGeometry> {
    unsafe {
        let g = f.CreatePathGeometry()?;
        let sink = g.Open()?;
        let toks = tokens(d);
        let (mut i, mut cmd) = (0usize, 'M');
        let (mut cur, mut start, mut last_c) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32), None::<(f32, f32)>);
        let mut open = false;
        let begin = if filled { D2D1_FIGURE_BEGIN_FILLED } else { D2D1_FIGURE_BEGIN_HOLLOW };
        let p = |x: f32, y: f32| Vector2 { X: x, Y: y };
        while i < toks.len() {
            if let Tok::Cmd(c) = toks[i] {
                cmd = c;
                i += 1;
                if c == 'Z' || c == 'z' {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                        open = false;
                    }
                    cur = start;
                    last_c = None;
                    continue;
                }
            }
            let rel = cmd.is_ascii_lowercase();
            let n = |k: usize| match toks.get(i + k) { Some(Tok::Num(v)) => *v, _ => 0.0 };
            let (ox, oy) = if rel { cur } else { (0.0, 0.0) };
            let need = match cmd.to_ascii_uppercase() { 'M' | 'L' => 2, 'H' | 'V' => 1, 'C' => 6, 'S' | 'Q' => 4, 'A' => 7, _ => 0 };
            if need == 0 || !matches!(toks.get(i), Some(Tok::Num(_))) {
                i += 1;
                continue;
            }
            let mut ctrl = None;
            match cmd.to_ascii_uppercase() {
                'M' => {
                    if open {
                        sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    }
                    cur = (ox + n(0), oy + n(1));
                    start = cur;
                    sink.BeginFigure(p(cur.0, cur.1), begin);
                    open = true;
                    cmd = if rel { 'l' } else { 'L' }; // more pairs = lines
                }
                'L' => {
                    cur = (ox + n(0), oy + n(1));
                    sink.AddLine(p(cur.0, cur.1));
                }
                'H' => {
                    cur.0 = if rel { cur.0 + n(0) } else { n(0) };
                    sink.AddLine(p(cur.0, cur.1));
                }
                'V' => {
                    cur.1 = if rel { cur.1 + n(0) } else { n(0) };
                    sink.AddLine(p(cur.0, cur.1));
                }
                'C' | 'S' => {
                    let (c1, c2, e) = if cmd.to_ascii_uppercase() == 'C' {
                        ((ox + n(0), oy + n(1)), (ox + n(2), oy + n(3)), (ox + n(4), oy + n(5)))
                    } else {
                        let c1 = last_c.map(|(x, y)| (2.0 * cur.0 - x, 2.0 * cur.1 - y)).unwrap_or(cur);
                        (c1, (ox + n(0), oy + n(1)), (ox + n(2), oy + n(3)))
                    };
                    sink.AddBezier(&D2D1_BEZIER_SEGMENT { point1: p(c1.0, c1.1), point2: p(c2.0, c2.1), point3: p(e.0, e.1) });
                    cur = e;
                    ctrl = Some(c2);
                }
                'Q' => {
                    let (c1, e) = ((ox + n(0), oy + n(1)), (ox + n(2), oy + n(3)));
                    sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT { point1: p(c1.0, c1.1), point2: p(e.0, e.1) });
                    cur = e;
                }
                'A' => {
                    let e = (ox + n(5), oy + n(6));
                    sink.AddArc(&D2D1_ARC_SEGMENT {
                        point: p(e.0, e.1),
                        size: D2D_SIZE_F { width: n(0), height: n(1) },
                        rotationAngle: n(2),
                        sweepDirection: if n(4) != 0.0 { D2D1_SWEEP_DIRECTION_CLOCKWISE } else { D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE },
                        arcSize: if n(3) != 0.0 { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL },
                    });
                    cur = e;
                }
                _ => {}
            }
            last_c = ctrl;
            i += need;
        }
        if open {
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
        sink.Close()?;
        Ok(g)
    }
}

#[derive(Clone, Copy)]
enum Tok {
    Cmd(char),
    Num(f32),
}

/// Splits path data into commands and numbers ("1.3.8" = 1.3 and .8, "2-4.7" = 2 and -4.7).
fn tokens(d: &str) -> Vec<Tok> {
    let b = d.as_bytes();
    let (mut out, mut i) = (Vec::new(), 0);
    while i < b.len() {
        let c = b[i] as char;
        if c.is_ascii_alphabetic() && c != 'e' && c != 'E' {
            out.push(Tok::Cmd(c));
            i += 1;
        } else if c == '-' || c == '+' || c == '.' || c.is_ascii_digit() {
            let s = i;
            i += 1;
            let mut dot = c == '.';
            while i < b.len() {
                let ch = b[i] as char;
                if ch.is_ascii_digit() {
                    i += 1;
                } else if ch == '.' && !dot {
                    dot = true;
                    i += 1;
                } else if (ch == 'e' || ch == 'E') && i + 1 < b.len() {
                    i += 1;
                    if b[i] == b'-' || b[i] == b'+' {
                        i += 1;
                    }
                } else {
                    break;
                }
            }
            out.push(Tok::Num(d[s..i].parse().unwrap_or(0.0)));
        } else {
            i += 1;
        }
    }
    out
}
