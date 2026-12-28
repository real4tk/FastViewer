// Keys and actions (phase 4a): every key goes through the key table (keys.rs: 1.x's actions, two keys each), and
// keys, mouse buttons and menus all run actions by their 1.x id through `do_action`. Also shuffle (X).
use super::*;
use crate::keys::{self, Combo, KeyMap};

/// What the mouse buttons can do (Settings > Mouse), in 1.x's order: (id, label).
pub(super) const MOUSE_CHOICES: [(&str, &str); 19] = [
    ("none", "Nothing"),
    ("previous", "Previous file"),
    ("next", "Next file"),
    ("play", "Play / pause"),
    ("skipBack", "Skip back"),
    ("skipForward", "Skip forward"),
    ("mute", "Mute"),
    ("fullscreen", "Full screen"),
    ("mini", "Mini player"),
    ("grid", "All files"),
    ("rotate", "Rotate right"),
    ("fit", "Fit to window"),
    ("info", "File info"),
    ("shuffle", "Shuffle on/off"),
    ("slideshow", "Slideshow"),
    ("pin", "Keep on top on/off"),
    ("showInFolder", "Show in folder"),
    ("openWith", "Open with"),
    ("close", "Close window"),
];

fn rng(seed: &mut u64) -> u64 {
    // xorshift64*
    *seed ^= *seed >> 12;
    *seed ^= *seed << 25;
    *seed ^= *seed >> 27;
    seed.wrapping_mul(0x2545_F491_4F6C_DD1D)
}

impl Viewer {
    pub(super) fn load_keys(&mut self) {
        self.keys = KeyMap::from_settings(&self.s);
    }

    /// Is this key combination one of `action`'s keys?
    pub(super) fn key_is(&self, vk: u16, shift: bool, ctrl: bool, action: &str) -> bool {
        self.keys.has(action, Combo { vk, mods: if ctrl { keys::CTRL } else { 0 } | if shift { keys::SHIFT } else { 0 } })
    }

    /// A button's tooltip: its text with the action's first key, e.g. "Delete (Delete)"; a text with more after it
    /// says where the key goes ("Mute{key}. Scroll to change the volume").
    pub(super) fn tipk(&self, text: &str, action: &str) -> String {
        let k = self.keys.text(action);
        if text.contains("{key}") {
            return text.replace("{key}", &if k.is_empty() { String::new() } else { format!(" ({k})") });
        }
        if k.is_empty() { text.to_string() } else { format!("{} ({})", text, k) }
    }

    /// The key text of an action for a menu item ("" = none).
    pub(super) fn keyt(&self, action: &str) -> String {
        self.keys.text(action)
    }

    /// A key that is nobody's inside the UI: Esc goes back, everything else is looked up in the key table.
    pub(super) fn key_action(&mut self, c: &mut Ctx, vk: u16, shift: bool, ctrl: bool, alt: bool) -> bool {
        let k = VIRTUAL_KEY(vk);
        if k == VK_ESCAPE && !alt {
            // Esc always goes back (it can't be given to an action)
            if self.vid.mini {
                self.toggle_mini(c);
            } else if self.slide.is_some() {
                self.toggle_slideshow(c);
            } else if self.fullscreen {
                self.act(c, A::Full);
            } else if self.info_open {
                self.toggle_info(c.ui, false);
            } else if (self.zoom(c.ui) - 1.0).abs() > 0.001 {
                self.zoom_to(c, 1.0, None, true);
            } else {
                return false;
            }
            return true;
        }
        let combo = Combo { vk, mods: if ctrl { keys::CTRL } else { 0 } | if shift { keys::SHIFT } else { 0 } | if alt { keys::ALT } else { 0 } };
        let Some(id) = self.keys.lookup(combo) else { return false };
        // a slideshow stops on its Play / pause key before anything plays or pauses
        if id == "play" && self.slide.is_some() && !self.is_av() {
            self.toggle_slideshow(c);
            return true;
        }
        self.do_action(c, id)
    }

    /// Runs an action by its 1.x id (keys, mouse buttons). false = nothing to do for the file on screen.
    pub(super) fn do_action(&mut self, c: &mut Ctx, id: &str) -> bool {
        let av = self.vid.player.is_some() || self.is_av();
        let video = self.vid.player.as_ref().map(|p| !p.audio_only()).unwrap_or(false);
        match id {
            "next" => self.step(c, 1),
            "previous" => self.step(c, -1),
            "first" | "last" if self.trimming() || self.ed.crop.is_some() => {}
            "first" => self.go_index(c, 0),
            "last" => {
                let n = self.files.len();
                if n > 0 {
                    self.go_index(c, n - 1)
                }
            }
            "shuffle" => self.toggle_shuffle(c),
            "grid" => self.act(c, A::Grid),
            "strip" => self.toggle_strip(c),
            "play" if av => self.toggle_play(c),
            "skipBack" if av => self.skip(c, -(self.s.skip_back as f64)),
            "skipForward" if av => self.skip(c, self.s.skip_forward as f64),
            "back5" if av => self.skip(c, -5.0),
            "forward5" if av => self.skip(c, 5.0),
            "frameBack" if video => self.frame_step(c, false),
            "frameForward" if video => self.frame_step(c, true),
            "loopA" if av => self.ab_point(c, M_LOOPA),
            "loopB" if av => self.ab_point(c, M_LOOPB),
            "loopStop" if av => self.ab_point(c, M_LOOPCLEAR),
            "repeat" if av => self.toggle_repeat(c),
            "stats" if av => self.toggle_stats(c.ui),
            "volumeUp" if av => {
                let v = self.s.volume + 0.05;
                self.set_volume(c, v, false)
            }
            "volumeDown" if av => {
                let v = self.s.volume - 0.05;
                self.set_volume(c, v, false)
            }
            "mute" if av => self.toggle_mute(c),
            "subtitles" if av => self.subs_toggle(c),
            "autoCaptions" if av => self.caps_make(c),
            "editSubs" if av => self.subed_toggle(c),
            "subsPrev" if av => return self.subs_step(c, false),
            "subsNext" if av => return self.subs_step(c, true),
            "subsEarlier" if av => return self.subs_shift(c, false),
            "subsLater" if av => return self.subs_shift(c, true),
            "words" => self.words_toggle(c),
            "burnCaptions" if av => self.burn_copy(c),
            "speedDown" if av => self.speed_step(c, -1),
            "speedUp" if av => self.speed_step(c, 1),
            "speedNormal" if av => self.set_speed(c, 1.0),
            "copyFrame" if video => self.copy_frame(c),
            "jumpBack" if av => self.jump_back(c),
            "saveFrame" if video => self.save_frame(c),
            // (a video whose player isn't open yet, right after a switch: trim_start waits for it)
            "trim" if video || self.cur.clone().is_some_and(|f| files::media_of(&f) == Some(Media::Video) && !self.player_knows(&f) && !util::flag("--crop-key-old")) => {
                self.trim_toggle(c)
            }
            "crop" => self.crop_toggle(c),
            "compatible" if video => self.compatible_copy(c),
            "changeCover" => self.change_cover(c),
            "toJpg" if self.cur.as_ref().and_then(|p| files::media_of(p)) == Some(Media::Photo) => self.convert_photo(c, "jpg"),
            "toPng" if self.cur.as_ref().and_then(|p| files::media_of(p)) == Some(Media::Photo) => self.convert_photo(c, "png"),
            "rotate" => self.act(c, A::Rotate),
            "rotateLeft" => self.act(c, A::RotateLeft),
            "saveRotation" => {
                if let Some(p) = self.shown.clone() {
                    if self.rotations.get(&p).copied().unwrap_or(0).rem_euclid(360) != 0 {
                        self.turn_save = Some((p, anim::now()));
                        self.save_turn(c);
                    } else {
                        c.ui.toast(fvlang::t("toast.nothingTurned"), I_ROTATE);
                    }
                }
            }
            "zoomIn" => self.act(c, A::ZoomIn),
            "zoomOut" => self.act(c, A::ZoomOut),
            "fit" => self.act(c, A::Fit),
            "actualSize" => self.act(c, A::Actual),
            "fullscreen" => self.act(c, A::Full),
            "mini" => self.act(c, A::Mini),
            "pin" => self.act(c, A::KeepOnTop),
            "slideshow" => self.act(c, A::Slideshow),
            "info" => self.act(c, A::Info),
            "open" => self.act(c, A::Open),
            "saveAs" => self.act(c, A::SaveAs),
            "copy" => self.act(c, A::Copy),
            "copyPath" => self.act(c, A::CopyPath),
            "showInFolder" => self.act(c, A::ShowFolder),
            "openWith" => self.act(c, A::OpenWith),
            // one press, one file: held, it went through the folder file after file (with the question off; code review,
            // 21 Dec 2026)
            "delete" if crate::window::KEY_HELD.get() && !util::flag("--hold-delete-old") => {}
            "delete" => self.act(c, A::Delete),
            "settings" => self.act(c, A::Settings),
            "close" => self.act(c, A::Close),
            "newWindow" => self.act(c, A::NewWindow),
            _ => return false,
        }
        true
    }

    // ------------------------------------------------------------------ shuffle

    /// Shuffle (X): a random order through the folder, starting from the file on screen. The grid keeps the folder's
    /// order; the strip follows the shuffled one.
    pub(super) fn toggle_shuffle(&mut self, c: &mut Ctx) {
        if self.files.len() < 2 {
            return;
        }
        if let Some(sorted) = self.sorted.take() {
            self.files = sorted;
            c.ui.toast(fvlang::t("toast.shuffleOff"), '\u{E8B1}');
        } else {
            self.sorted = Some(self.files.clone());
            let cur = self.cur_index();
            let mut seed = (anim::clock() * 1e9) as u64 ^ 0x9E37_79B9_7F4A_7C15 ^ self.hwnd as u64;
            let n = self.files.len();
            for i in (1..n).rev() {
                let j = (rng(&mut seed) % (i as u64 + 1)) as usize;
                self.files.swap(i, j);
            }
            // the file on screen first: "next" then walks through all the others once
            if let Some(p) = cur.and_then(|i| self.sorted.as_ref().unwrap().get(i)).map(|e| e.path.clone()) {
                if let Some(at) = self.files.iter().position(|e| e.path == p) {
                    self.files.swap(0, at);
                }
            }
            c.ui.toast(fvlang::t("toast.shuffleOn"), '\u{E8B1}');
        }
        self.plan(c);
        self.update_texts(c.ui);
        self.strip_fill(c);
    }

    /// The folder changed while shuffling: files that went leave the shuffled order, new ones join at random places
    /// after the file on screen. Returns the order to use.
    pub(super) fn shuffle_merge(&mut self, list: Vec<Entry>) -> Vec<Entry> {
        if self.sorted.is_none() {
            return list;
        }
        // (by table, not every file against every file: a shuffled folder of 5000 held the window for seconds at every change:
        // second code review, J3; sizes and dates may have changed: the fresh entries are taken)
        let fresh: HashMap<&PathBuf, &Entry> = list.iter().map(|e| (&e.path, e)).collect();
        let had: std::collections::HashSet<&PathBuf> = self.files.iter().map(|e| &e.path).collect();
        let out: Vec<Entry> = self.files.iter().filter_map(|e| fresh.get(&e.path).map(|x| (*x).clone())).collect();
        let cur = self.cur.as_ref().and_then(|p| out.iter().position(|e| &e.path == p)).unwrap_or(0);
        let mut seed = (anim::clock() * 1e9) as u64 ^ 0xD1B5_4A32_D192_ED03;
        // new files: each at a random place after the one on screen
        let lo = (cur + 1).min(out.len());
        let mut new: Vec<(usize, u64, &Entry)> = Vec::new();
        for e in list.iter().filter(|e| !had.contains(&e.path)) {
            new.push((lo + (rng(&mut seed) % (out.len() - lo + 1) as u64) as usize, rng(&mut seed), e));
        }
        new.sort_by_key(|n| (n.0, n.1));
        let mut merged = Vec::with_capacity(out.len() + new.len());
        let mut new = new.into_iter().peekable();
        for (i, e) in out.into_iter().enumerate() {
            while new.peek().is_some_and(|n| n.0 == i) {
                merged.push(new.next().unwrap().2.clone());
            }
            merged.push(e);
        }
        merged.extend(new.map(|n| n.2.clone()));
        let out = merged;
        self.sorted = Some(list);
        out
    }

    /// The folder's own order (the grid shows it also while shuffling): each file's place, by path.
    pub(super) fn folder_rank(&self) -> Option<HashMap<PathBuf, usize>> {
        self.sorted.as_ref().map(|s| s.iter().enumerate().map(|(i, e)| (e.path.clone(), i)).collect())
    }

    pub fn t_settings_scroll(&mut self, c: &mut Ctx, to: f32) {
        if let Some(s) = self.settings_scroll.filter(|&s| c.ui.alive(s)) {
            if let Kind::Scroll(sc) = &mut c.ui.nm(s).kind {
                let v = to.clamp(0.0, sc.max.max(0.0));
                sc.offset.set(v);
            }
            c.ui.layout_dirty = true;
            c.ui.touch(s);
        }
    }
    pub fn t_settings_open(&self) -> bool {
        self.settings_page.is_some()
    }
    pub fn t_info_open(&self) -> bool {
        self.info_open
    }
    /// A mouse button as the window gets it (the grid and Settings take "back" first).
    pub fn t_mouse(&mut self, c: &mut Ctx, button: &str) {
        use crate::window::App;
        let (msg, wp) = match button {
            "middle" => (WM_MBUTTONUP, WPARAM(0)),
            "back" => (WM_XBUTTONUP, WPARAM(1 << 16)),
            _ => (WM_XBUTTONUP, WPARAM(2 << 16)),
        };
        let _ = self.msg(c, msg, wp, LPARAM(0));
    }
    pub fn t_shuffle(&self) -> bool {
        self.sorted.is_some()
    }
    pub fn t_do(&mut self, c: &mut Ctx, id: &str) -> bool {
        self.do_action(c, id)
    }
    pub fn t_key_text(&self, id: &str) -> String {
        self.keys.text(id)
    }
    pub fn t_key_alt(&mut self, c: &mut Ctx, vk: u16, shift: bool, ctrl: bool) -> bool {
        use crate::window::App;
        self.key_alt(c, vk, shift, ctrl)
    }
}
