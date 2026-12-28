// The "..." menus and the right-click menu (phase 4a), from one model: 1.x's item ids, their order and which are
// switched off, kept in 1.x's settings lines (SPEC-1x-4a.md section 3):
//   topMenu=id,id,-id,...     videoMenu=...      ("-" = switched off; written only when not the usual menu)
// The top "..." menu, the video "..." menu and the right-click menu (1.32.0: a photo gets the top menu; a video or
// song gets the video menu with the top menu's File and View groups as side menus) are all built from it, and
// Settings > Buttons edits it. Items 2.0 can't do yet (crop, trim, convert, captions...) stay in the line, unseen.
use super::*;
use crate::keys;

pub struct MenuDef {
    pub id: &'static str,
    /// English (a constant can't call fvlang): `label()` gives it in the language in use.
    pub label_en: &'static str,
    pub icon: char,
    pub group: u8,
    /// 2.0 has it (the others come with the editor / captions: kept in the line, not listed).
    pub built: bool,
}
impl MenuDef {
    pub fn label(&self) -> &'static str {
        fvlang::tr_from(&["menu.", "item."], self.label_en)
    }
}
const fn d(id: &'static str, label: &'static str, icon: char, group: u8) -> MenuDef {
    MenuDef { id, label_en: label, icon, group, built: true }
}
const fn later(id: &'static str, label: &'static str, icon: char, group: u8) -> MenuDef {
    MenuDef { id, label_en: label, icon, group, built: false }
}

/// The top "..." menu: group 0 = File, 1 = View (1.x's ids and order, then 2.0's own).
pub const TOP: &[MenuDef] = &[
    d("saveAs", "Save as", '\u{E74E}', 0),
    d("copy", "Copy", '\u{E8C8}', 0),
    d("copyPath", "Copy file path", '\u{E71B}', 0),
    d("showInFolder", "Show in folder", '\u{E838}', 0),
    d("delete", "Delete", '\u{E74D}', 0),
    d("convert", "Convert to JPG / PNG", '\u{E8AB}', 0),
    d("wallpaper", "Set as desktop background", '\u{E7F9}', 0),
    d("rotate", "Rotate right", '\u{E7AD}', 1),
    d("rotateLeft", "Rotate left", '\u{F1A0}', 1),
    d("saveRotation", "Save rotation to file", '\u{F1B5}', 1),
    d("crop", "Crop", '\u{E7A8}', 1),
    d("mini", "Mini player", '\u{E944}', 1),
    d("pin", "Keep on top", '\u{E718}', 1),
    d("slideshow", "Slideshow", '\u{E786}', 1),
    d("shuffle", "Shuffle", '\u{E8B1}', 1),
    d("grid", "All files", '\u{E8A9}', 1),
    d("info", "File info", '\u{E946}', 1),
    d("newWindow", "New window", '\u{F1B7}', 1),
];

/// The video "..." menu: groups 0-4, a line between groups (1.x's ids and order, then 2.0's own).
pub const VIDEO: &[MenuDef] = &[
    later("speeds", "Speed", '\u{E916}', 0),
    d("repeat", "Repeat", '\u{E8EE}', 1),
    d("samePitch", "Same pitch at any speed", '\u{EC4F}', 1),
    d("playNext", "Play the next file at the end", '\u{F1AA}', 1),
    d("startOver", "Start over", '\u{E72C}', 1),
    d("copyFrame", "Copy frame", '\u{F1B4}', 1),
    d("saveFrame", "Save frame", '\u{E722}', 1),
    d("frameBack", "Previous frame", '\u{F1A5}', 2),
    d("frameForward", "Next frame", '\u{F1A6}', 2),
    d("loopA", "Loop from here (A)", '\u{F1A7}', 2),
    d("loopB", "Loop until here (B)", '\u{F1A8}', 2),
    d("sound", "Sound tracks", '\u{F1DB}', 3),
    d("changeCover", "Change cover", '\u{E8D6}', 3),
    d("subtitles", "Subtitles", '\u{E7F0}', 3),
    d("trim", "Trim", '\u{E8C6}', 4),
    d("crop", "Crop", '\u{E7A8}', 4),
    // (before the two rarer ones: a 1280 x 720 window shows all but the last row)
    d("discord", "Send to Discord", super::editor::I_DISCORD, 4),
    d("compatible", "Make compatible copy", '\u{E895}', 4),
    d("smooth", "Make smoother", '\u{EC4A}', 4),
];

/// Menu item numbers: an action by its place in keys::ACTIONS, or one of the few that are not key actions.
pub const M_ACTION: u32 = 8000;
const M_WALLPAPER: u32 = 8900;
pub const M_RECENT_REMOVE: u32 = 8910;
pub const M_RECENT_CLEAR: u32 = 8911;

/// A menu's items in the user's order: (id, shown). Ids this version doesn't know stay where they are.
#[derive(Clone, Debug, PartialEq)]
pub struct MenuOrder(pub Vec<(String, bool)>);

impl MenuOrder {
    pub fn usual(defs: &[MenuDef]) -> MenuOrder {
        MenuOrder(defs.iter().map(|d| (d.id.to_string(), true)).collect())
    }
    /// 1.x's rules: tokens trimmed, a leading "-" = switched off, repeated ids skipped, known ids missing from the
    /// line added at the end (shown). No line = the usual menu.
    pub fn parse(line: Option<&str>, defs: &[MenuDef]) -> MenuOrder {
        let Some(line) = line else { return Self::usual(defs) };
        let mut v: Vec<(String, bool)> = Vec::new();
        for tok in line.split(',') {
            let tok = tok.trim();
            let id = tok.trim_start_matches('-');
            if id.is_empty() || v.iter().any(|(x, _)| x == id) {
                continue;
            }
            v.push((id.to_string(), !tok.starts_with('-')));
        }
        for d in defs {
            // (new in 2.0.0: a menu the user ordered gets it after the last row of its group that shows, not at the very end)
            if d.id == "discord" && !v.iter().any(|(x, _)| x == d.id) {
                let same = |x: &str| defs.iter().any(|k| k.id == x && k.group == d.group);
                let at = v.iter().rposition(|(x, on)| *on && same(x)).or_else(|| v.iter().rposition(|(x, _)| same(x)));
                v.insert(at.map_or(v.len(), |i| i + 1), (d.id.to_string(), true));
            }
            if !v.iter().any(|(x, _)| x == d.id) {
                v.push((d.id.to_string(), true));
            }
        }
        MenuOrder(v)
    }
    /// The settings line, or None when it is the usual menu (nothing switched off, the usual order).
    pub fn line(&self, defs: &[MenuDef]) -> Option<String> {
        if *self == Self::usual(defs) {
            return None;
        }
        Some(self.0.iter().map(|(id, on)| if *on { id.clone() } else { format!("-{id}") }).collect::<Vec<_>>().join(","))
    }
}

impl Viewer {
    pub(super) fn menu_order(&self, video: bool) -> MenuOrder {
        if video { MenuOrder::parse(self.s.line("videoMenu"), VIDEO) } else { MenuOrder::parse(self.s.line("topMenu"), TOP) }
    }
    pub(super) fn set_menu_order(&mut self, video: bool, o: &MenuOrder) {
        let key = if video { "videoMenu" } else { "topMenu" };
        match o.line(if video { VIDEO } else { TOP }) {
            Some(l) => self.s.set_line(key, &l),
            None => self.s.remove_line(key),
        }
        self.save();
    }

    fn action_item(&self, action: &str, icon: char, label: &str) -> MenuItem {
        let id = keys::index(action).map(|i| M_ACTION + i as u32).unwrap_or(0);
        // (a running slideshow: its row stops it)
        if action == "slideshow" && self.slide.is_some() {
            return MenuItem::item(id, Some('\u{E71A}'), fvlang::t("menu.stopSlideshow"), &self.keyt(action));
        }
        MenuItem::item(id, Some(icon), label, &self.keyt(action))
    }
    fn action_check(&self, action: &str, icon: char, label: &str, on: bool) -> MenuItem {
        let id = keys::index(action).map(|i| M_ACTION + i as u32).unwrap_or(0);
        let mut m = MenuItem::check(id, label, on).with_icon(icon);
        m.key = self.keyt(action);
        m
    }

    /// One top-menu item as a menu row (None: not for this file, or not built yet).
    fn top_item(&self, def: &MenuDef) -> Option<MenuItem> {
        if !def.built {
            return None;
        }
        let media = self.cur.as_ref().and_then(|p| files::media_of(p));
        Some(match def.id {
            "wallpaper" => {
                if media != Some(Media::Photo) {
                    return None;
                }
                MenuItem::item(M_WALLPAPER, Some(def.icon), def.label(), "")
            }
            "mini" if media == Some(Media::Music) => return None,
            "rotate" | "rotateLeft" | "saveRotation" if media == Some(Media::Music) => return None,
            "saveRotation" => {
                let turned = self.shown.as_ref().map(|p| self.rotations.get(p).copied().unwrap_or(0).rem_euclid(360) != 0).unwrap_or(false);
                let mut m = self.action_item(def.id, def.icon, def.label());
                // (a photo's turn is written only into a JPEG: rotations.rs; agent round 19 Dec 2026: a HEIC offered it,
                // then said "only JPEG photos for now")
                let ext = self.shown.as_ref().and_then(|p| p.extension()).map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                let jpeg = ["jpg", "jpeg", "jfif", "jpe"].contains(&ext.as_str()) || util::flag("--turn-menu-old");
                m.enabled = turned && (media == Some(Media::Video) || (media == Some(Media::Photo) && jpeg));
                // greyed for the photo's kind (not for "nothing turned yet"): it says why, when pointed at
                if media == Some(Media::Photo) && !jpeg && !util::flag("--turn-tip-old") {
                    m.tip = fvlang::t("turn.onlyJpegTip").into();
                }
                m
            }
            "convert" => {
                if media != Some(Media::Photo) {
                    return None;
                }
                let ext = self.cur.as_ref().and_then(|p| p.extension()).map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
                let jpg = matches!(ext.as_str(), "jpg" | "jpeg" | "jfif");
                let png = ext == "png";
                if jpg {
                    self.action_item("toPng", def.icon, fvlang::t("action.toPng"))
                } else if png {
                    self.action_item("toJpg", def.icon, fvlang::t("action.toJpg"))
                } else {
                    MenuItem::sub(Some(def.icon), def.label(), vec![self.action_item("toJpg", def.icon, "JPG"), self.action_item("toPng", def.icon, "PNG")])
                }
            }
            "crop" if media == Some(Media::Music) => return None,
            "pin" => self.action_check("pin", def.icon, def.label(), self.s.pinned),
            "shuffle" => self.action_check("shuffle", def.icon, def.label(), self.sorted.is_some()),
            id => self.action_item(id, def.icon, def.label()),
        })
    }

    /// The top menu's rows in the user's order, per group (0 File, 1 View), switched-off items left out.
    fn top_groups(&self) -> [Vec<MenuItem>; 2] {
        self.top_groups_of(|_| true)
    }
    fn top_groups_of(&self, want: impl Fn(&str) -> bool) -> [Vec<MenuItem>; 2] {
        let mut g: [Vec<MenuItem>; 2] = [Vec::new(), Vec::new()];
        for (id, on) in &self.menu_order(false).0 {
            let Some(def) = TOP.iter().find(|d| d.id == id) else { continue };
            if !*on || !want(id) {
                continue;
            }
            if let Some(it) = self.top_item(def) {
                g[def.group.min(1) as usize].push(it);
            }
        }
        g
    }

    /// The top menu's rows as one list: a line between groups, File / View headings when each group sits together.
    fn top_rows(&self) -> Vec<MenuItem> {
        let order = self.menu_order(false);
        // (the mini player's button is always on the bar: no second one here, unless the user made this menu themself)
        let twice = self.s.line("topMenu").is_none() && self.ch.acts.values().any(|a| *a == A::Mini) && !util::flag("--mini-btn-old");
        let mut rows: Vec<(u8, MenuItem)> = Vec::new();
        for (id, on) in &order.0 {
            let Some(def) = TOP.iter().find(|d| d.id == id) else { continue };
            if !*on || (twice && def.id == "mini") {
                continue;
            }
            if let Some(it) = self.top_item(def) {
                rows.push((def.group, it));
            }
        }
        // does any group come back after another one started? then no headings (a group would show twice)
        let mut runs = 0;
        let mut last = 255u8;
        for (g, _) in &rows {
            if *g != last {
                runs += 1;
                last = *g;
            }
        }
        let headings = runs <= 2;
        let mut out = Vec::new();
        let mut last = 255u8;
        for (g, it) in rows {
            if g != last {
                if last != 255 {
                    out.push(MenuItem::sep());
                }
                if headings {
                    out.push(MenuItem::heading(if g == 0 { fvlang::t("menu.file") } else { fvlang::t("menu.view") }));
                }
                last = g;
            }
            out.push(it);
        }
        out
    }

    /// Buttons that are on none of the look's bars (the bar editor took them off): their actions stay reachable here.
    fn hidden_top(&self) -> Vec<MenuItem> {
        let has = |a: A| self.ch.acts.values().any(|x| *x == a);
        let mut v = Vec::new();
        if !has(A::Open) {
            v.push(self.action_item("open", I_OPEN, fvlang::t("menu.openDots")));
        }
        if !has(A::OpenWith) {
            v.push(self.action_item("openWith", I_OPENWITH, fvlang::t("menu.openWithDots")));
        }
        if !self.is_av() && !self.is_song() {
            if !has(A::Fit) && self.ch.zoom_pct.is_none() {
                v.push(self.action_item("fit", I_FIT, fvlang::t("action.fit")));
            }
            if !has(A::ZoomIn) && self.ch.zoom_slider.is_none() {
                v.push(self.action_item("zoomIn", I_ZIN, fvlang::t("action.zoomIn")));
                v.push(self.action_item("zoomOut", I_ZOUT, fvlang::t("action.zoomOut")));
            }
        }
        if !has(A::Full) {
            v.push(self.action_item("fullscreen", self.full_icon(), self.full_name()));
        }
        v
    }

    fn hidden_video(&self) -> Vec<MenuItem> {
        // (put away because the bar was too full: listed here too)
        let has = |a: A| self.ch.acts.iter().any(|(i, x)| *x == a && !self.ch.low_put.contains(i));
        let mut v = Vec::new();
        let playing = self.vid.player.as_ref().map(|p| p.playing()).unwrap_or(false);
        if !has(A::Play) {
            v.push(self.action_item("play", if playing { '\u{E769}' } else { I_PLAY }, if playing { fvlang::t("menu.pause") } else { fvlang::t("menu.play") }));
        }
        if !has(A::SkipBack) {
            v.push(self.action_item("skipBack", '\u{E892}', &fvlang::tn("menu.backSecs", (self.s.skip_back) as i64, &[])));
        }
        if !has(A::SkipFwd) {
            v.push(self.action_item("skipForward", '\u{E893}', &fvlang::tn("menu.forwardSecs", (self.s.skip_forward) as i64, &[])));
        }
        if !has(A::Mute) {
            v.push(self.action_item("mute", '\u{E767}', if self.s.muted { fvlang::t("menu.unmute") } else { fvlang::t("menu.mute") }));
            v.push(self.action_item("volumeUp", '\u{E767}', fvlang::t("action.volumeUp")));
            v.push(self.action_item("volumeDown", '\u{E767}', fvlang::t("action.volumeDown")));
        }
        if !has(A::SpeedMenu) {
            v.push(self.action_item("speedDown", '\u{E916}', fvlang::t("action.speedDown")));
            v.push(self.action_item("speedUp", '\u{E916}', fvlang::t("action.speedUp")));
            v.push(self.action_item("speedNormal", '\u{E916}', fvlang::t("action.speedNormal")));
        }
        v
    }

    pub(super) fn is_song(&self) -> bool {
        self.cur.as_ref().and_then(|p| files::media_of(p)) == Some(Media::Music)
    }

    fn with_hidden(mut rows: Vec<MenuItem>, hidden: Vec<MenuItem>) -> Vec<MenuItem> {
        if !hidden.is_empty() {
            if !rows.is_empty() {
                rows.push(MenuItem::sep());
            }
            rows.push(MenuItem::heading(fvlang::t("menu.hiddenButtons")));
            rows.extend(hidden);
        }
        rows
    }

    fn settings_item(&self) -> MenuItem {
        self.action_item("settings", I_SETTINGS, fvlang::t("set.title"))
    }

    /// The video menu's rows in the user's order: a line between groups; "Stop A-B loop" after the last loop item
    /// shown while a loop point is set; the sound choice only for a clip with several tracks.
    fn video_rows(&self) -> Vec<MenuItem> {
        self.video_rows_of(|_| true)
    }
    fn video_rows_of(&self, want: impl Fn(&str) -> bool) -> Vec<MenuItem> {
        let song = self.is_song() || self.vid.player.as_ref().map(|p| p.audio_only()).unwrap_or(false);
        let order = self.menu_order(true);
        let shown: Vec<&MenuDef> = order.0.iter().filter(|(_, on)| *on).filter_map(|(id, _)| VIDEO.iter().find(|d| d.id == id)).filter(|d| d.built && want(d.id)).collect();
        let last_loop = shown.iter().rposition(|d| d.id == "loopA" || d.id == "loopB");
        let looping = self.vid.ab.0.is_some() || self.vid.ab.1.is_some();
        let mut out: Vec<MenuItem> = Vec::new();
        let mut last = 255u8;
        for (k, def) in shown.iter().enumerate() {
            let mut rows: Vec<MenuItem> = Vec::new();
            match def.id {
                "repeat" => rows.push(self.action_check("repeat", def.icon, def.label(), self.s.repeat)),
                "samePitch" => rows.push(MenuItem::check(M_PITCH, def.label(), self.s.keep_pitch).with_icon(def.icon)),
                "playNext" => rows.push(MenuItem::check(M_ENDNEXT, def.label(), self.s.play_next).with_icon(def.icon)),
                "startOver" => rows.push(MenuItem::item(M_STARTOVER, Some(def.icon), def.label(), "")),
                "copyFrame" | "frameBack" | "frameForward" | "saveFrame" | "trim" | "crop" | "compatible" | "smooth" | "discord" if song => {}
                "smooth" => rows.push(self.smooth_row(def.icon, def.label())),
                "discord" => rows.push(self.discord_row(def.icon, def.label())),
                // (1.x: songs only; "Change cover..." for every song, MP3 only works: the others are told)
                "changeCover" if !self.is_song() => {}
                "changeCover" => rows.push(self.action_item("changeCover", def.icon, fvlang::t("cover.menu"))),
                "sound" => rows.extend(self.track_rows()),
                "subtitles" => rows.extend(self.subs_rows()),
                id => rows.push(self.action_item(id, def.icon, def.label())),
            }
            if Some(k) == last_loop && looping {
                rows.push(self.action_item("loopStop", '\u{E8BB}', fvlang::t("action.loopStop")));
            }
            if rows.is_empty() {
                continue;
            }
            if def.group != last {
                if last != 255 && !out.is_empty() {
                    out.push(MenuItem::sep());
                }
                last = def.group;
            }
            out.extend(rows);
        }
        out
    }

    /// "..."'s rows: what a narrow window put away (not what the menu lists anyway: "Mini player" twice, agent round
    /// 19 Dec 2026), then the user's items and hidden buttons.
    fn more_rows(&self, ui: &Ui) -> Vec<MenuItem> {
        let top = Self::with_hidden(self.top_rows(), self.hidden_top());
        let mut put = self.hidden_items(ui);
        if !util::flag("--menu-twice-old") {
            let item = |m: &MenuItem| matches!(m.kind, crate::ui::ItemKind::Item);
            put.retain(|m| !item(m) || !top.iter().any(|t| item(t) && t.label == m.label));
            if !put.iter().any(item) {
                put.clear();
            }
        }
        put.extend(top);
        put
    }

    /// The top "..." menu: what a narrow window put away, the user's items, hidden buttons, then Settings (always last).
    pub(super) fn open_more(&mut self, c: &mut Ctx, kb: bool) {
        let more = self.ch.acts.iter().find(|(_, a)| **a == A::More).map(|(id, _)| *id).unwrap_or(c.ui.root);
        let mut items = self.more_rows(c.ui);
        if !items.is_empty() {
            items.push(MenuItem::sep());
        }
        items.push(self.settings_item());
        c.ui.open_menu(more, items, kb);
    }

    /// The video "..." menu.
    pub(super) fn video_menu(&mut self, c: &mut Ctx) {
        let owner = self.ch.acts.iter().find(|(_, a)| **a == A::VideoMore).map(|(id, _)| *id).unwrap_or(c.ui.root);
        let mut items = Self::with_hidden(self.video_rows(), self.hidden_video());
        if items.is_empty() {
            // everything switched off: say where to choose (it opens Settings)
            items.push(MenuItem::item(M_ACTION + keys::index("settings").unwrap_or(0) as u32, Some(I_SETTINGS), fvlang::t("menu.chooseHere"), ""));
        }
        c.ui.open_menu(owner, items, c.ui.focus_visible);
    }

    /// May the right-click menu open now? Not with no file, Settings / the grid / a dialog / a menu open, a press on
    /// the picture held (hold for 2x, a press that may become one, panning, the mini player's move).
    pub(super) fn stage_menu_allowed(&self, ui: &Ui) -> bool {
        if self.cur.is_none() || self.shown.is_none() || self.chrome_hidden() || ui.modal.is_some() || self.dialog.is_some() || self.set.eyedrop || self.editing() {
            return false;
        }
        let left_down = unsafe {
            let swapped = GetSystemMetrics(SM_SWAPBUTTON) != 0;
            GetAsyncKeyState(if swapped { VK_RBUTTON.0 } else { VK_LBUTTON.0 } as i32) < 0
        };
        // tests press through the viewer, not the real mouse: the viewer's own state counts there
        let left_down = if self.test.is_some() && !util::flag("--real-pointer") { false } else { left_down };
        !(left_down || ui.captured.is_some() || self.vid.press.is_some() || self.pan_from.is_some() || self.vid.mini_drag.is_some())
    }

    /// The right-click menu (beta.7): what people right-click for comes first (Play, Full screen, Copy), the rest is
    /// in side menus, so it stays a short list in any window. The user's order and switched-off items are followed.
    /// `--right-old` = before.
    pub(super) fn stage_menu_items(&self) -> Vec<MenuItem> {
        if util::flag("--right-old") {
            return self.stage_menu_long();
        }
        let failed = self.cur.as_ref().and_then(|p| self.slots.get(p)).map(|s| s.failed.is_some()).unwrap_or(false);
        let av = (self.is_av() || self.vid.player.is_some()) && !failed;
        let song = self.is_song();
        let full = self.action_item("fullscreen", self.full_icon(), self.full_name());
        let is_full = |m: &MenuItem| m.id == full.id;
        let mut parts: Vec<Vec<MenuItem>> = Vec::new();
        let mut side: Vec<MenuItem> = Vec::new();
        // the first rows of a video or song, and of a photo
        const FIRST_AV: [&str; 1] = ["copyFrame"];
        // ("Send to Discord" has a side menu of its own, so it can't be inside one)
        const MAIN_AV: [&str; 5] = ["repeat", "subtitles", "trim", "crop", "discord"];
        const FIRST: [&str; 1] = ["copy"];
        const MAIN: [&str; 3] = ["rotate", "crop", "delete"];
        if av {
            let playing = self.vid.player.as_ref().map(|p| p.playing()).unwrap_or(false);
            let play = self.action_item("play", if playing { '\u{E769}' } else { I_PLAY }, if playing { fvlang::t("menu.pause") } else { fvlang::t("menu.play") });
            let hidden: Vec<MenuItem> = self.hidden_video().into_iter().filter(|m| m.id != play.id).collect();
            let mut first = vec![play, full.clone()];
            first.extend(self.video_rows_of(|id| FIRST_AV.contains(&id)));
            parts.push(first);
            let mut main: Vec<MenuItem> = self.video_rows_of(|id| MAIN_AV.contains(&id)).into_iter().filter(|m| !matches!(m.kind, ItemKind::Separator)).collect();
            // (a loop that is on: its way out is near)
            if self.vid.ab.0.is_some() || self.vid.ab.1.is_some() {
                main.push(self.action_item("loopStop", '\u{E8BB}', fvlang::t("action.loopStop")));
            }
            parts.push(main);
            let stop = self.action_item("loopStop", ' ', "").id;
            let mut rest = self.video_rows_of(|id| !FIRST_AV.contains(&id) && !MAIN_AV.contains(&id));
            rest.retain(|m| m.id != stop || m.id == 0);
            let rest = Self::with_hidden(rest, hidden);
            if !rest.is_empty() {
                side.push(MenuItem::sub(Some(if song { '\u{E8D6}' } else { '\u{E714}' }), fvlang::t(if song { "menu.song" } else { "menu.video" }), rest));
            }
        } else {
            let mut first = vec![full.clone()];
            first.extend(self.top_groups_of(|id| FIRST.contains(&id)).into_iter().flatten());
            parts.push(first);
            let [f, v] = self.top_groups_of(|id| MAIN.contains(&id));
            parts.push(v.into_iter().chain(f).collect());
        }
        let main_crop = !av || self.menu_order(true).0.iter().any(|(id, on)| id == "crop" && *on);
        let [file, mut view] = self.top_groups_of(|id| if av { id != "crop" || !main_crop } else { !FIRST.contains(&id) && !MAIN.contains(&id) });
        // (a side menu has none of its own: "Convert to JPG / PNG" becomes its two rows)
        let file: Vec<MenuItem> = file
            .into_iter()
            .flat_map(|m| match m.kind {
                ItemKind::Sub(_) => vec![self.action_item("toJpg", '\u{E8AB}', fvlang::t("action.toJpg")), self.action_item("toPng", '\u{E8AB}', fvlang::t("action.toPng"))],
                _ => vec![m],
            })
            .collect();
        let hidden: Vec<MenuItem> = self.hidden_top().into_iter().filter(|m| !is_full(m)).collect();
        if !hidden.is_empty() {
            if !view.is_empty() {
                view.push(MenuItem::sep());
            }
            view.extend(hidden);
        }
        if !file.is_empty() {
            side.push(MenuItem::sub(Some('\u{E8E5}'), fvlang::t("menu.file"), file));
        }
        if !view.is_empty() {
            side.push(MenuItem::sub(Some('\u{E7F9}'), fvlang::t("menu.view"), view));
        }
        side.push(self.settings_item());
        parts.push(side);
        let mut items: Vec<MenuItem> = Vec::new();
        for p in parts.into_iter().filter(|p| !p.is_empty()) {
            if !items.is_empty() {
                items.push(MenuItem::sep());
            }
            items.extend(p);
        }
        items
    }

    /// The right-click menu's rows (1.32.0): a photo gets the top menu; a video or song the video menu, with the top
    /// menu's File and View groups as side menus (so it never gets taller than the screen). Settings is always last.
    fn stage_menu_long(&self) -> Vec<MenuItem> {
        let failed = self.cur.as_ref().and_then(|p| self.slots.get(p)).map(|s| s.failed.is_some()).unwrap_or(false);
        let av = (self.is_av() || self.vid.player.is_some()) && !failed;
        let mut items: Vec<MenuItem>;
        if av {
            items = Self::with_hidden(self.video_rows(), self.hidden_video());
            let [file, mut view] = self.top_groups();
            let ht = self.hidden_top();
            if !ht.is_empty() {
                if !view.is_empty() {
                    view.push(MenuItem::sep());
                }
                view.extend(ht);
            }
            if !items.is_empty() && (!file.is_empty() || !view.is_empty()) {
                items.push(MenuItem::sep());
            }
            if !file.is_empty() {
                items.push(MenuItem::sub(Some('\u{E8E5}'), fvlang::t("menu.file"), file));
            }
            if !view.is_empty() {
                items.push(MenuItem::sub(Some('\u{E7F9}'), fvlang::t("menu.view"), view));
            }
        } else {
            items = Self::with_hidden(self.top_rows(), self.hidden_top());
        }
        if !items.is_empty() {
            items.push(MenuItem::sep());
        }
        items.push(self.settings_item());
        items
    }

    pub(super) fn context_menu(&mut self, c: &mut Ctx, id: Id, x: f32, y: f32) {
        // only on the picture itself (the stage), and only when the right button also went down there
        if id != self.stage && id != c.ui.root && Some(id) != self.failed_card {
            return;
        }
        if !self.stage_menu_allowed(c.ui) {
            return;
        }
        // a release without a press opens nothing, also while the focus ring shows (1.x; until 1 Dec 2026 a showing
        // focus ring let it through); the menu key and Shift+F10 open it
        let kb = c.ui.context_kb;
        if !std::mem::take(&mut self.rdown_on_stage) && !kb && (self.test.is_none() || util::flag("--strict-context")) {
            return;
        }
        let items = self.stage_menu_items();
        c.ui.open_context(id, x, y, items, kb);
        // the controls don't fade while it is open
        self.last_activity = anim::now();
    }

    /// A menu row was picked: actions by their number. True if it was one of these.
    pub(super) fn menu_action(&mut self, c: &mut Ctx, item: u32) -> bool {
        if item == M_WALLPAPER {
            self.act(c, A::Wallpaper);
            return true;
        }
        if item >= M_ACTION && ((item - M_ACTION) as usize) < keys::ACTIONS.len() {
            let id = keys::ACTIONS[(item - M_ACTION) as usize].id;
            self.do_action(c, id);
            return true;
        }
        false
    }

    // ------------------------------------------------------------------ tests
    /// The rows of a menu as text: "..." (top), "video", "right" (the right-click menu).
    pub fn t_menu_text(&self, ui: &Ui, which: &str) -> String {
        fn rows(items: &[MenuItem], out: &mut Vec<String>) {
            for it in items {
                match &it.kind {
                    ItemKind::Separator => out.push("|".into()),
                    ItemKind::Heading => out.push(format!("[{}]", it.label)),
                    ItemKind::Sub(sub) => {
                        let mut inner = Vec::new();
                        rows(sub, &mut inner);
                        out.push(format!("{} > ({})", it.label, inner.join(", ")));
                    }
                    ItemKind::Check(on) => out.push(format!("{}{}{}", it.label, if *on { " [x]" } else { " [ ]" }, if it.key.is_empty() { String::new() } else { format!(" <{}>", it.key) })),
                    ItemKind::Item => out.push(format!("{}{}{}", it.label, if it.enabled { "" } else { " (off)" }, if it.key.is_empty() { String::new() } else { format!(" <{}>", it.key) })),
                    ItemKind::Pair(ch) => out.push(format!("{} [{}]", it.label, ch.iter().map(|c| c.1.as_str()).collect::<Vec<_>>().join("] ["))),
                }
            }
        }
        let items = match which {
            "video" => Self::with_hidden(self.video_rows(), self.hidden_video()),
            "right" => self.stage_menu_items(),
            _ => {
                let mut v = self.more_rows(ui);
                v.push(MenuItem::sep());
                v.push(self.settings_item());
                v
            }
        };
        let mut out = Vec::new();
        rows(&items, &mut out);
        out.join(", ")
    }
    /// The right-click menu against the long one: what is no longer in it, what is in it twice, its rows and height.
    pub fn t_right_check(&self, ui: &Ui) -> String {
        fn ids(items: &[MenuItem], out: &mut Vec<(u32, String)>) {
            for it in items {
                match &it.kind {
                    ItemKind::Separator | ItemKind::Heading => {}
                    ItemKind::Sub(s) => ids(s, out),
                    _ => out.push((it.id, it.label.clone())),
                }
            }
        }
        let (now, long) = (self.stage_menu_items(), self.stage_menu_long());
        let (mut a, mut b) = (Vec::new(), Vec::new());
        ids(&now, &mut a);
        ids(&long, &mut b);
        let lost: Vec<&str> = b.iter().filter(|x| !a.iter().any(|y| y.0 == x.0)).map(|x| x.1.as_str()).collect();
        let twice: Vec<&str> = a.iter().enumerate().filter(|(i, x)| a[..*i].iter().any(|y| y.0 == x.0)).map(|x| x.1.1.as_str()).collect();
        let deep = now.iter().any(|m| matches!(&m.kind, ItemKind::Sub(s) if s.iter().any(|k| matches!(k.kind, ItemKind::Sub(_)))));
        let tall = |v: &[MenuItem]| v.iter().map(|m| m.height(ui.theme.item_h)).sum::<f32>() + 2.0 * ui.theme.menu_pad;
        let side = now.iter().filter_map(|m| if let ItemKind::Sub(s) = &m.kind { Some(tall(s)) } else { None }).fold(0.0, f32::max);
        format!("lost={lost:?} twice={twice:?} deep={deep} rows={} first={} tall={:.0} side={side:.0} before={:.0} of {:.0}", now.len(), now[0].label, tall(&now), tall(&long), ui.h)
    }
    pub fn t_set_menu_line(&mut self, key: &str, line: Option<&str>) {
        match line {
            Some(l) => self.s.set_line(key, l),
            None => self.s.remove_line(key),
        }
    }
    pub fn t_stage_menu_allowed(&self, ui: &Ui) -> bool {
        self.stage_menu_allowed(ui)
    }
}
