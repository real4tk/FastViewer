// A text box: caret, selection (mouse and keyboard), word moves, undo/redo, clipboard, and IME composition shown
// inline (underlined) with the IME's candidate window placed at the caret. Single-line, or (`multi`, phase 4c: the
// subtitle editor's line) wrapped over several lines: Enter starts a new line, Up / Down move between lines, the
// text scrolls up and down.
use crate::anim;
use crate::gfx::Cmd;
use crate::text::{TextStyle, TextSys};
use crate::theme::Theme;
use crate::util::{Color, Rect};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

pub struct TextBox {
    pub text: String,
    /// Byte positions.
    pub caret: usize,
    pub anchor: usize,
    pub scroll: f32,
    pub placeholder: String,
    /// IME composition (not yet part of the text) and its cursor (UTF-16 units inside it).
    pub comp: String,
    pub comp_cursor: usize,
    undo: Vec<(String, usize)>,
    redo: Vec<(String, usize)>,
    pub last_edit: f64,
    pub drag: bool,
    pub max_len: usize,
    /// An icon at the start (the search box's magnifier).
    pub icon: Option<char>,
    /// A clear button at the end while there is text (the search box).
    pub clear: bool,
    /// Several lines (wrapped; Enter = a new line). `scroll` is then vertical.
    pub multi: bool,
    /// The width the text wraps at (multi), from the box's last place.
    wrap_w: f32,
}

const PAD: f32 = 11.0;
/// Multi-line: the space above and below the text.
const PADY: f32 = 7.0;

fn u16_pos(s: &str, byte: usize) -> u32 {
    s[..byte.min(s.len())].encode_utf16().count() as u32
}
fn byte_pos(s: &str, u16pos: u32) -> usize {
    let mut n = 0u32;
    for (i, ch) in s.char_indices() {
        if n >= u16pos {
            return i;
        }
        n += ch.len_utf16() as u32;
    }
    s.len()
}
fn class(c: char) -> u8 {
    if c.is_alphanumeric() || c == '_' {
        2
    } else if c.is_whitespace() {
        0
    } else {
        1
    }
}

impl TextBox {
    pub fn new(placeholder: &str) -> TextBox {
        TextBox {
            text: String::new(),
            caret: 0,
            anchor: 0,
            scroll: 0.0,
            placeholder: placeholder.into(),
            comp: String::new(),
            comp_cursor: 0,
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: 0.0,
            drag: false,
            max_len: 4096,
            icon: None,
            clear: false,
            multi: false,
            wrap_w: 200.0,
        }
    }
    pub fn multi_line(placeholder: &str) -> TextBox {
        TextBox { multi: true, ..TextBox::new(placeholder) }
    }
    fn wrap_at(&mut self, t: &Theme, r: Rect) {
        if self.multi {
            self.wrap_w = self.inner(t, r).w.max(10.0);
        }
    }
    fn lw(&self) -> f32 {
        if self.multi { self.wrap_w } else { f32::INFINITY }
    }

    /// The text's own area inside the box (after the icon, before the clear button), in window DIPs.
    pub fn inner(&self, t: &Theme, r: Rect) -> Rect {
        let pad = if t.pills { 14.0 } else { PAD };
        let left = if self.icon.is_some() { pad + 24.0 } else { pad };
        let right = if self.clear { 30.0 } else { pad };
        Rect::new(r.x + left, r.y, (r.w - left - right).max(0.0), r.h)
    }
    /// The clear button's square (only while there is text).
    pub fn clear_rect(&self, r: Rect) -> Option<Rect> {
        (self.clear && !self.text.is_empty()).then(|| Rect::new(r.r() - 30.0, r.y + (r.h - 24.0) / 2.0, 24.0, 24.0))
    }

    fn style(&self, t: &Theme) -> TextStyle {
        let mut s = t.body;
        s.ellipsis = false;
        s.wrap = self.multi;
        s
    }

    pub fn sel(&self) -> (usize, usize) {
        (self.caret.min(self.anchor), self.caret.max(self.anchor))
    }
    pub fn selected(&self) -> &str {
        let (a, b) = self.sel();
        &self.text[a..b]
    }

    fn save_undo(&mut self) {
        self.undo.push((self.text.clone(), self.caret));
        if self.undo.len() > 200 {
            self.undo.remove(0);
        }
        self.redo.clear();
    }

    pub fn set(&mut self, s: &str) {
        self.save_undo();
        self.text = s.into();
        self.caret = self.text.len();
        self.anchor = self.caret;
    }

    /// Another text in the box with no undo back to the one before (the subtitle editor fills it per line: Ctrl+Z
    /// must never bring another line's words into this one).
    /// Tests: steps Ctrl+Z can take back.
    pub fn undo_len(&self) -> usize {
        self.undo.len()
    }

    pub fn set_fresh(&mut self, s: &str) {
        self.text = s.into();
        self.caret = self.text.len();
        self.anchor = self.caret;
        self.undo.clear();
        self.redo.clear();
    }

    pub fn insert(&mut self, s: &str) {
        let multi = self.multi;
        let s: String = s.chars().filter(|c| *c != '\r' && (multi || *c != '\n')).collect();
        self.save_undo();
        let (a, b) = self.sel();
        let room = self.max_len.saturating_sub(self.text.len() - (b - a));
        let mut s = s;
        while s.len() > room {
            s.pop();
        }
        self.text.replace_range(a..b, &s);
        self.caret = a + s.len();
        self.anchor = self.caret;
        self.last_edit = anim::now();
    }

    fn delete_sel_or(&mut self, back: bool, word: bool) -> bool {
        let (a, b) = self.sel();
        if a != b {
            self.save_undo();
            self.text.replace_range(a..b, "");
            self.caret = a;
        } else {
            let to = if back { self.prev(self.caret, word) } else { self.next(self.caret, word) };
            if to == self.caret {
                return false;
            }
            self.save_undo();
            let (x, y) = (to.min(self.caret), to.max(self.caret));
            self.text.replace_range(x..y, "");
            self.caret = x;
        }
        self.anchor = self.caret;
        true
    }

    fn prev(&self, p: usize, word: bool) -> usize {
        let before = &self.text[..p];
        if !word {
            return before.char_indices().last().map(|(i, _)| i).unwrap_or(0);
        }
        let chars: Vec<(usize, char)> = before.char_indices().collect();
        let mut i = chars.len();
        while i > 0 && class(chars[i - 1].1) == 0 {
            i -= 1;
        }
        if i == 0 {
            return 0;
        }
        let k = class(chars[i - 1].1);
        while i > 0 && class(chars[i - 1].1) == k {
            i -= 1;
        }
        chars.get(i).map(|c| c.0).unwrap_or(0)
    }
    fn next(&self, p: usize, word: bool) -> usize {
        let after = &self.text[p..];
        if !word {
            return after.chars().next().map(|c| p + c.len_utf8()).unwrap_or(p);
        }
        let mut it = after.char_indices().peekable();
        let k = match it.peek() {
            Some((_, c)) => class(*c),
            None => return p,
        };
        let mut end = after.len();
        let mut in_space = false;
        for (i, c) in after.char_indices() {
            let cl = class(c);
            if !in_space && cl != k {
                in_space = true;
            }
            if in_space && cl != 0 {
                end = i;
                break;
            }
        }
        p + end
    }

    /// Returns (key used, text changed).
    pub fn key(&mut self, ts: &mut TextSys, t: &Theme, r: Rect, k: VIRTUAL_KEY, shift: bool, ctrl: bool) -> (bool, bool) {
        let before = self.text.clone();
        self.wrap_at(t, r);
        let mut used = true;
        let mv = |me: &mut TextBox, to: usize| {
            me.caret = to;
            if !shift {
                me.anchor = to;
            }
        };
        match k {
            VK_LEFT => {
                let (a, b) = self.sel();
                if a != b && !shift {
                    mv(self, a)
                } else {
                    let p = self.prev(self.caret, ctrl);
                    mv(self, p)
                }
            }
            VK_RIGHT => {
                let (a, b) = self.sel();
                if a != b && !shift {
                    mv(self, b)
                } else {
                    let p = self.next(self.caret, ctrl);
                    mv(self, p)
                }
            }
            VK_HOME if self.multi && !ctrl => {
                let p = self.line_end(ts, t, false);
                mv(self, p)
            }
            VK_END if self.multi && !ctrl => {
                let p = self.line_end(ts, t, true);
                mv(self, p)
            }
            VK_UP | VK_DOWN if self.multi => {
                let p = self.line_step(ts, t, k == VK_DOWN);
                mv(self, p)
            }
            VK_HOME => mv(self, 0),
            VK_END => {
                let e = self.text.len();
                mv(self, e)
            }
            VK_BACK => {
                self.delete_sel_or(true, ctrl);
            }
            VK_DELETE => {
                self.delete_sel_or(false, ctrl);
            }
            _ if ctrl => match k.0 as u8 {
                b'A' => {
                    self.anchor = 0;
                    self.caret = self.text.len();
                }
                b'C' => {
                    let s = self.selected().to_string();
                    if !s.is_empty() {
                        clipboard_set(&s);
                    }
                }
                b'X' => {
                    let s = self.selected().to_string();
                    // (another app holding the clipboard: the text stays rather than being lost)
                    if !s.is_empty() && clipboard_set(&s) {
                        self.delete_sel_or(true, false);
                    }
                }
                b'V' => {
                    if let Some(s) = clipboard_get() {
                        self.insert(&s);
                    }
                }
                b'Z' => {
                    if let Some((s, c)) = if shift { self.redo.pop() } else { self.undo.pop() } {
                        let cur = (self.text.clone(), self.caret);
                        if shift { self.undo.push(cur) } else { self.redo.push(cur) }
                        self.text = s;
                        self.caret = c.min(self.text.len());
                        self.anchor = self.caret;
                    }
                }
                b'Y' => {
                    if let Some((s, c)) = self.redo.pop() {
                        self.undo.push((self.text.clone(), self.caret));
                        self.text = s;
                        self.caret = c.min(self.text.len());
                        self.anchor = self.caret;
                    }
                }
                _ => used = false,
            },
            // printable keys arrive as WM_CHAR; claim them so they are not app shortcuts
            _ => used = !ctrl && (k.0 >= 0x30 && k.0 <= 0x5A || k.0 >= 0xBA && k.0 <= 0xE2 || k == VK_SPACE || k.0 >= 0x60 && k.0 <= 0x6F),
        }
        self.last_edit = anim::now();
        self.keep_caret_visible(ts, t, r);
        (used, self.text != before)
    }

    pub fn blur(&mut self) {
        self.comp.clear();
        self.anchor = self.caret;
    }

    fn layout(&self, ts: &mut TextSys, t: &Theme) -> crate::text::Laid {
        ts.layout(&self.shown_text(), self.style(t), self.lw())
    }
    /// Multi-line: the caret's place (x, top, line height) in the text's own coordinates.
    fn caret_xyh(&self, ts: &mut TextSys, t: &Theme) -> (f32, f32, f32) {
        let l = self.layout(ts, t);
        let p = if self.comp.is_empty() { u16_pos(&self.text, self.caret) } else { u16_pos(&self.text, self.sel().0) + self.comp_cursor as u32 };
        TextSys::caret_xyh(&l.layout.0, p)
    }
    /// Multi-line: the start or end of the caret's line.
    fn line_end(&self, ts: &mut TextSys, t: &Theme, end: bool) -> usize {
        let (_, cy, ch) = self.caret_xyh(ts, t);
        let l = ts.layout(&self.text, self.style(t), self.lw());
        let at = |x: f32| byte_pos(&self.text, TextSys::hit_point(&l.layout.0, x, cy + ch / 2.0));
        let (start, p) = (at(-10.0), at(100000.0));
        if !end {
            return start;
        }
        // the far end of a line that ends with a line break: before the break, not after it
        if p > start && self.text[..p].ends_with('\n') { p - 1 } else { p }
    }
    /// Multi-line: the place one line up or down (the start / end of the text past the first / last line).
    fn line_step(&self, ts: &mut TextSys, t: &Theme, down: bool) -> usize {
        let (cx, cy, ch) = self.caret_xyh(ts, t);
        let l = ts.layout(&self.text, self.style(t), self.lw());
        let ty = if down { cy + ch * 1.5 } else { cy - ch * 0.5 };
        if ty < 0.0 {
            return 0;
        }
        if ty > l.h.max(ch) {
            return self.text.len();
        }
        byte_pos(&self.text, TextSys::hit_point(&l.layout.0, cx, ty))
    }
    /// The text with the IME composition inserted at the caret.
    fn shown_text(&self) -> String {
        if self.comp.is_empty() {
            self.text.clone()
        } else {
            let (a, b) = self.sel();
            format!("{}{}{}", &self.text[..a], self.comp, &self.text[b..])
        }
    }

    pub fn caret_x(&self, ts: &mut TextSys, t: &Theme) -> f32 {
        let l = self.layout(ts, t);
        let p = if self.comp.is_empty() { u16_pos(&self.text, self.caret) } else { u16_pos(&self.text, self.sel().0) + self.comp_cursor as u32 };
        TextSys::caret_x(&l.layout.0, p)
    }

    pub fn keep_caret_visible(&mut self, ts: &mut TextSys, t: &Theme, r: Rect) {
        self.wrap_at(t, r);
        if self.multi {
            let (_, cy, ch) = self.caret_xyh(ts, t);
            let vis = (r.h - 2.0 * PADY).max(10.0);
            if cy + ch - self.scroll > vis {
                self.scroll = cy + ch - vis;
            } else if cy - self.scroll < 0.0 {
                self.scroll = cy;
            }
            let total = self.layout(ts, t).h;
            self.scroll = self.scroll.min((total - vis).max(0.0)).max(0.0);
            return;
        }
        let cx = self.caret_x(ts, t);
        let vis = self.inner(t, r).w.max(10.0);
        if cx - self.scroll > vis {
            self.scroll = cx - vis;
        } else if cx - self.scroll < 0.0 {
            self.scroll = cx;
        }
        let total = self.layout(ts, t).w;
        self.scroll = self.scroll.min((total - vis + 2.0).max(0.0)).max(0.0);
    }

    fn pos_at(&mut self, ts: &mut TextSys, t: &Theme, r: Rect, x: f32, y: f32) -> usize {
        self.wrap_at(t, r);
        let l = ts.layout(&self.text, self.style(t), self.lw());
        let p = if self.multi {
            TextSys::hit_point(&l.layout.0, x - self.inner(t, r).x, y - r.y - PADY + self.scroll)
        } else {
            TextSys::hit_point(&l.layout.0, x - self.inner(t, r).x + self.scroll, 4.0)
        };
        byte_pos(&self.text, p)
    }

    pub fn mouse_down(&mut self, ts: &mut TextSys, t: &Theme, r: Rect, x: f32, y: f32, clicks: u32) {
        let p = self.pos_at(ts, t, r, x, y);
        if clicks == 2 {
            self.anchor = self.prev(self.next(p, false).min(self.text.len()), true).min(p);
            self.caret = self.next(self.anchor, true);
            if self.caret < p {
                self.caret = self.next(p, true);
            }
        } else if clicks >= 3 {
            self.anchor = 0;
            self.caret = self.text.len();
        } else {
            self.caret = p;
            self.anchor = p;
            self.drag = true;
        }
        self.last_edit = anim::now();
    }

    pub fn mouse_drag(&mut self, ts: &mut TextSys, t: &Theme, r: Rect, x: f32, y: f32) {
        if self.drag {
            self.caret = self.pos_at(ts, t, r, x, y);
            self.keep_caret_visible(ts, t, r);
            self.last_edit = anim::now();
        }
    }

    /// Caret rectangle in window DIPs (for the IME candidate window).
    pub fn caret_rect(&self, ts: &mut TextSys, t: &Theme, r: Rect) -> Rect {
        if self.multi {
            let (cx, cy, ch) = self.caret_xyh(ts, t);
            return Rect::new(self.inner(t, r).x + cx, r.y + PADY + cy - self.scroll, 1.0, ch);
        }
        let x = self.inner(t, r).x + self.caret_x(ts, t) - self.scroll;
        Rect::new(x, r.y + 6.0, 1.0, r.h - 12.0)
    }

    /// Drawn like the look's other boxes (drop-downs, key boxes): a pill in pill looks (Halo, Liquid Glass), an outlined
    /// capsule in outlined ones (Ink), else Windows 11's box with its bottom line (accent when typing in it).
    pub fn paint(&mut self, ts: &mut TextSys, t: &Theme, r: Rect, focused: bool, enabled: bool, hover: f32, clear_hover: f32, out: &mut Vec<Cmd>) {
        let rad = if t.pills { r.h / 2.0 } else { t.r_small };
        if !t.outlined {
            out.push(Cmd::Rect { r, radius: rad, fill: t.control });
        }
        if hover > 0.001 && !focused {
            out.push(Cmd::Rect { r, radius: rad, fill: t.hover.alpha(0.7 * hover) });
        }
        if t.pills || t.outlined {
            // typing in it: the outline turns the text colour (3:1 or more on any look)
            let edge = if focused { t.text.alpha(0.6) } else { t.control_edge };
            out.push(Cmd::Stroke { r, radius: rad, color: edge, width: if focused { 1.5 } else { 1.0 } });
        } else {
            out.push(Cmd::Stroke { r, radius: rad, color: t.control_edge, width: 1.0 });
            // bottom line: thin grey, 2 px accent when focused (Windows 11); an accent that hides on the box: the text colour
            out.push(Cmd::Clip(r));
            let acc = if crate::theme::contrast(crate::theme::over(t.accent, t.control), crate::theme::over(t.control, t.window)) < 1.6 { t.text } else { t.accent };
            let (lh, lc) = if focused { (2.0, acc) } else { (1.0, t.text2.alpha(0.6)) };
            out.push(Cmd::Rect { r: Rect::new(r.x, r.b() - lh, r.w, lh), radius: 0.0, fill: lc });
            out.push(Cmd::Unclip);
        }
        if let Some(ic) = self.icon {
            let l = ts.layout(&ic.to_string(), t.icon_small, f32::INFINITY);
            let pad = if t.pills { 14.0 } else { PAD };
            crate::paint::icon_at(out, &l, r.x + pad + 8.0, r.cy(), if focused || !self.text.is_empty() { t.text } else { t.text2 });
        }
        if let Some(cr) = self.clear_rect(r) {
            if clear_hover > 0.001 {
                out.push(Cmd::Rect { r: cr, radius: 12.0, fill: t.hover.alpha(clear_hover) });
            }
            let l = ts.layout("\u{E8BB}", t.icon_small, f32::INFINITY);
            crate::paint::icon_at(out, &l, cr.cx(), cr.cy(), t.text2);
        }
        self.wrap_at(t, r);
        let inner = self.inner(t, r);
        if self.multi {
            self.paint_multi(ts, t, r, inner, focused, enabled, out);
            return;
        }
        out.push(Cmd::Clip(Rect::new(inner.x - 1.0, r.y, inner.w + 2.0, r.h)));
        let shown = self.shown_text();
        let st = self.style(t);
        if shown.is_empty() {
            let l = ts.layout(&self.placeholder, t.body, inner.w);
            out.push(Cmd::Text { layout: l.layout.clone(), x: inner.x, y: (r.y + (r.h - l.h) / 2.0).round(), color: t.text2 });
        } else {
            let l = if self.comp.is_empty() {
                ts.layout(&shown, st, f32::INFINITY)
            } else {
                // composition underlined: a fresh layout (not cached, changes with every key)
                let l = ts.make(&shown, &st, 100000.0).unwrap_or_else(|_| ts.layout(&shown, st, f32::INFINITY));
                let start = u16_pos(&self.text, self.sel().0);
                let len = self.comp.encode_utf16().count() as u32;
                unsafe {
                    let _ = l.layout.0.SetUnderline(true, windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_RANGE { startPosition: start, length: len });
                }
                l
            };
            let y = (r.y + (r.h - l.h) / 2.0).round();
            let x0 = inner.x - self.scroll;
            let (a, b) = self.sel();
            if a != b && self.comp.is_empty() && focused {
                for (sx, sw) in TextSys::range_x(&l.layout.0, u16_pos(&self.text, a), u16_pos(&self.text, b) - u16_pos(&self.text, a)) {
                    out.push(Cmd::Rect { r: Rect::new(x0 + sx, r.y + 6.0, sw, r.h - 12.0), radius: 0.0, fill: t.selection });
                }
            }
            out.push(Cmd::Text { layout: l.layout.clone(), x: x0, y, color: if enabled { t.text } else { t.text_off } });
        }
        self.paint_caret(ts, t, r, focused, out);
        out.push(Cmd::Unclip);
    }

    fn paint_caret(&self, ts: &mut TextSys, t: &Theme, r: Rect, focused: bool, out: &mut Vec<Cmd>) {
        if focused {
            let el = anim::now() - self.last_edit;
            let on = el >= 5.0 || ((el / 0.53).floor() as i64) % 2 == 0;
            if on {
                let cr = self.caret_rect(ts, t, r);
                out.push(Cmd::Rect { r: Rect::new(cr.x.round(), cr.y, 1.0, cr.h), radius: 0.0, fill: t.text });
            }
        }
    }

    /// Multi-line: the text from the top, wrapped, scrolled up and down; selection over every line it spans.
    #[allow(clippy::too_many_arguments)]
    fn paint_multi(&mut self, ts: &mut TextSys, t: &Theme, r: Rect, inner: Rect, focused: bool, enabled: bool, out: &mut Vec<Cmd>) {
        let clip = Rect::new(inner.x - 1.0, r.y + 2.0, inner.w + 2.0, r.h - 4.0);
        out.push(Cmd::Clip(clip));
        let shown = self.shown_text();
        let st = self.style(t);
        let y0 = r.y + PADY - self.scroll;
        if shown.is_empty() {
            let l = ts.layout(&self.placeholder, st, inner.w);
            out.push(Cmd::Text { layout: l.layout.clone(), x: inner.x, y: (r.y + PADY).round(), color: t.text2 });
        } else {
            let l = if self.comp.is_empty() {
                ts.layout(&shown, st, self.wrap_w)
            } else {
                let l = ts.make(&shown, &st, self.wrap_w).unwrap_or_else(|_| ts.layout(&shown, st, self.wrap_w));
                let start = u16_pos(&self.text, self.sel().0);
                let len = self.comp.encode_utf16().count() as u32;
                unsafe {
                    let _ = l.layout.0.SetUnderline(true, windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_RANGE { startPosition: start, length: len });
                }
                l
            };
            let (a, b) = self.sel();
            if a != b && self.comp.is_empty() && focused {
                for (sx, sy, sw, sh) in TextSys::range_rects(&l.layout.0, u16_pos(&self.text, a), u16_pos(&self.text, b) - u16_pos(&self.text, a)) {
                    out.push(Cmd::Rect { r: Rect::new(inner.x + sx, y0 + sy, sw.max(4.0), sh), radius: 0.0, fill: t.selection });
                }
            }
            out.push(Cmd::Text { layout: l.layout.clone(), x: inner.x, y: y0.round(), color: if enabled { t.text } else { t.text_off } });
        }
        self.paint_caret(ts, t, r, focused, out);
        out.push(Cmd::Unclip);
    }
}

// ------------------------------------------------------------------ clipboard

thread_local! {
    /// This thread's window (each window has its own thread). One for all was the newest window's: once that one was closed,
    /// copy and paste were dead in the others (second code review, G2).
    pub static CLIP_HWND: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

/// `--sandbox`: the text clipboard of a test (the user's own clipboard is theirs).
static TEST_CLIP: std::sync::Mutex<Option<String>> = std::sync::Mutex::new(None);

pub fn clipboard_set(s: &str) -> bool {
    if crate::shell::sandbox() {
        crate::util::log(&format!("sandbox: copied text {s:?} (a test's own clipboard)"));
        if crate::util::flag("--clip-busy") {
            return crate::util::flag("--cut-old");
        }
        *TEST_CLIP.lock().unwrap() = Some(s.to_string());
        return true;
    }
    use windows::Win32::{Foundation::*, System::{DataExchange::*, Memory::*, Ole::CF_UNICODETEXT}};
    unsafe {
        let hwnd = HWND(CLIP_HWND.get() as _);
        // (another app may hold it for a moment)
        let mut tries = 0;
        while OpenClipboard(Some(hwnd)).is_err() {
            tries += 1;
            if tries > 10 {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        let mut set = false;
        let _ = EmptyClipboard();
        let w: Vec<u16> = s.encode_utf16().chain(std::iter::once(0)).collect();
        if let Ok(h) = GlobalAlloc(GMEM_MOVEABLE, w.len() * 2) {
            let p = GlobalLock(h) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(w.as_ptr(), p, w.len());
                let _ = GlobalUnlock(h);
                set = SetClipboardData(CF_UNICODETEXT.0 as u32, Some(HANDLE(h.0))).is_ok();
            }
        }
        let _ = CloseClipboard();
        set
    }
}

pub fn clipboard_get() -> Option<String> {
    if crate::shell::sandbox() {
        return TEST_CLIP.lock().unwrap().clone();
    }
    use windows::Win32::{Foundation::*, System::{DataExchange::*, Memory::*, Ole::CF_UNICODETEXT}};
    unsafe {
        let hwnd = HWND(CLIP_HWND.get() as _);
        OpenClipboard(Some(hwnd)).ok()?;
        let r = (|| {
            let h = GetClipboardData(CF_UNICODETEXT.0 as u32).ok()?;
            let g = HGLOBAL(h.0);
            let p = GlobalLock(g) as *const u16;
            if p.is_null() {
                return None;
            }
            let mut n = 0;
            while *p.add(n) != 0 {
                n += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(p, n));
            let _ = GlobalUnlock(g);
            Some(s)
        })();
        let _ = CloseClipboard();
        r
    }
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
// PASTE AT THE END OF app\src\textbox.rs.  Needs some TEXT on the clipboard (it is only read, never changed or printed).
#[cfg(test)]
mod s5_clip {
    use std::sync::mpsc::channel;
    use windows::Win32::System::DataExchange::IsClipboardFormatAvailable;
    use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;

    fn window() -> windows::Win32::Foundation::HWND {
        let o = crate::window::Options { x: 100, y: 100, w: 500, h: 400, scale: None, hidden: true, open_fade: false };
        crate::window::create(&o, true).unwrap()
    }
    /// (another program may hold the clipboard for a moment)
    fn reads() -> bool {
        (0..20).any(|_| {
            let ok = super::clipboard_get().is_some();
            if !ok {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            ok
        })
    }

    #[test]
    fn s5_g2_the_clipboard_works_after_the_newest_window_closed() {
        assert!(unsafe { IsClipboardFormatAvailable(13) }.is_ok(), "PRECONDITION: copy some text first, then run again");
        let (up, is_up) = channel();
        let (go, may_go) = channel::<()>();
        // window A, on its own thread like every FastViewer window
        let a = std::thread::spawn(move || {
            let h = window();
            let before = reads();
            up.send(()).unwrap();
            may_go.recv().unwrap();
            let after = reads();
            let _ = unsafe { DestroyWindow(h) };
            (before, after)
        });
        is_up.recv().unwrap();
        // window B opens and closes
        std::thread::spawn(|| {
            let h = window();
            unsafe { DestroyWindow(h) }.unwrap();
        })
        .join()
        .unwrap();
        go.send(()).unwrap();
        let (before, after) = a.join().unwrap();
        assert!(before, "PRECONDITION: paste works in window A at first");
        assert!(after, "paste in window A must still work after window B was closed");
    }
}

