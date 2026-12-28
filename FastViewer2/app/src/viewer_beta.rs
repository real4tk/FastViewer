// Phase 5: the first-start card for a 2.0 beta's settings (the user's rule, 6 Dec 2026).
//
// When FastViewer 2.0 first takes over a 2.0 beta's settings, everything 1.x and the beta both hold but set
// differently stays as in 1.x, and goes on this card (fvmigrate::store::Store::beta_choices). One row per setting, in
// the words of its Settings row: "Beta: Mini player · 1.x: Nothing", and a switch that starts OFF (1.x's value). "Done"
// keeps the switched-on ones from the beta (Store::settle_beta) and the list is finished for good; "Ask me later" or
// Esc closes it and 2.0 asks again at the next start (1.x's values count meanwhile). Shown only when there is
// something to choose, once per start, in the first window.
use super::*;

/// One row of the card: what `settle_beta` takes, the setting's name, its two values in words.
pub(super) struct BetaRow {
    pub item: String,
    pub name: String,
    pub beta: String,
    pub now: String,
    pub usual_2: bool,
}

pub(super) struct BetaCard {
    pub card: Id,
    pub rows: Vec<(Id, String)>,
}

fn get<'a>(l: &'a [(String, String)], k: &str) -> Option<&'a str> {
    l.iter().rev().find(|(a, _)| a == k).map(|(_, v)| v.as_str())
}

fn on_off(b: bool) -> String {
    fvlang::t(if b { "beta.on" } else { "beta.off" }).to_string()
}

/// A Settings value seen through 2.0's own reading of the line (so the words are what 2.0 would use).
fn parsed(lines: &[(String, String)]) -> Settings {
    Settings::parse(&lines.iter().map(|(k, v)| format!("{k}={v}\r\n")).collect::<String>())
}

/// The setting's name (its Settings row) and its value in words, for one side of a choice.
pub(super) fn describe(item: &str, lines: &[(String, String)]) -> (String, String) {
    let t = |k: &str| fvlang::t(k).to_string();
    let s = parsed(lines);
    let opt = |keys: &[&str], i: usize| keys.get(i).map(|k| t(k)).unwrap_or_else(|| i.to_string());
    let raw = get(lines, item).unwrap_or("").to_string();
    match item {
        "@custom" => {
            let name = get(lines, "customName").unwrap_or("").to_string();
            let base = get(lines, "customBase").unwrap_or("").to_string();
            (t("page.custom"), if name.is_empty() { base } else { format!("{name} ({base})") })
        }
        "look" => (t("set.look"), crate::theme::LookId::try_parse(&raw).map(|l| l.name().to_string()).unwrap_or(raw)),
        "lookMode" => (t("set.darkLight"), opt(&["set.darkLight.o0", "set.darkLight.o1", "set.darkLight.o2"], s.look_mode.min(2) as usize)),
        "animations" => {
            let i = match s.animations.as_str() { "Full" => 1, "Reduced" => 2, "Off" => 3, _ => 0 };
            (t("set.motion"), opt(&["set.motion.o0", "set.glow.o2", "set.motion.o2", "set.glow.o0"], i))
        }
        "order" => (t("set.order"), opt(&["set.order.o0", "set.order.o1", "set.order.o2", "set.order.o3"], s.order as usize)),
        "show" => (t("set.show"), opt(&["set.show.o0", "set.show.o1", "set.show.o2", "set.show.o3", "set.show.o4"], s.show as usize)),
        "wrap" => (t("set.wrap"), on_off(s.wrap)),
        "slideSeconds" => (t("set.slideSpeed"), opt(&["set.secs2", "set.secs4", "set.secs8"], match s.slide_seconds { 0..=2 => 0, 3..=4 => 1, _ => 2 })),
        "hideDelay" => {
            let h = s.hide_delay;
            let i = if h <= 0.0 || h > 60.0 { 3 } else if h < 2.0 { 0 } else if h < 4.0 { 1 } else { 2 };
            (t("set.hideAfter"), opt(&["set.hide15", "set.hide25", "set.hide5", "set.hideAfter.never"], i))
        }
        "confirmDelete" => (t("set.confirmDelete"), on_off(s.confirm_delete)),
        "strip" => (t("set.strip"), on_off(s.strip)),
        "actualSize" => (t("set.actualSize"), on_off(s.actual_size)),
        "pinned" => (t("set.keepOnTop"), on_off(s.pinned)),
        "rotateLeft" => (t("set.rotateTurns"), opt(&["set.rotateTurns.o0", "set.rotateTurns.o1"], (raw == "1") as usize)),
        "saveRotation" => (t("set.saveTurns"), on_off(s.save_rotation)),
        "autoplay" => (t("set.autoplay"), on_off(s.autoplay)),
        "loop" => (t("set.repeat"), on_off(s.repeat)),
        "speedPitch" => (t("menu.samePitch"), on_off(s.keep_pitch)),
        "resume" => (t("set.resume"), on_off(s.resume)),
        "evenVolume" => (t("set.evenVolume"), on_off(s.even_volume)),
        "miniVolume" => (t("set.miniVolume"), on_off(s.mini_volume)),
        "centerPlay" => (t("set.centerPlay"), opt(&["set.show", "set.centerPlay.o1", "set.centerPlay.o2"], s.center_play.min(2) as usize)),
        "dim" => (t("set.dim"), on_off(s.dim)),
        "fadePaused" => (t("set.fadePaused"), on_off(s.fade_paused)),
        "playNext" => (t("set.atEnd"), opt(&["set.atEnd.o0", "set.atEnd.o1"], s.play_next as usize)),
        "skipBack" => (t("set.skipBack"), fvlang::tf("beta.seconds", &[("n", &s.skip_back.to_string())])),
        "skipForward" => (t("set.skipForward"), fvlang::tf("beta.seconds", &[("n", &s.skip_forward.to_string())])),
        "tips" => (t("set.tips"), on_off(s.tips)),
        "wheelZooms" => (t("set.wheel"), opt(&["set.wheel.o0", "set.wheel.o1"], s.wheel_zooms as usize)),
        "preload" => (t("set.preload"), if s.preload == 0 { t("set.glow.o0") } else { s.preload.to_string() }),
        "keepReady" => (t("set.keepReady"), on_off(s.keep_ready)),
        "gridNames" => (t("beta.gridNames"), on_off(s.grid_names)),
        "gridSize" => (t("beta.gridSize"), opt(&["set.counter.o1", "grid.medium", "grid.large"], s.grid_size.min(2) as usize)),
        "gridSort" => (t("beta.gridSort"), opt(&["sort.folder", "sort.name", "sort.newest", "sort.oldest", "sort.largest", "sort.smallest", "sort.longest", "sort.shortest"], s.grid_sort.min(7) as usize)),
        "soundChoice" => (t("beta.soundChoice"), if s.sound_choice == 0 { t("beta.allTracks") } else { fvlang::tf("beta.trackN", &[("n", &s.sound_choice.to_string())]) }),
        "soundVol" => (t("beta.soundVol"), s.sound_vol.iter().map(|v| format!("{v} %")).collect::<Vec<_>>().join(", ")),
        "soundMix" => (t("beta.soundMix"), on_off(s.sound_separate)),
        "keepSpeed" => (t("beta.keepSpeed"), on_off(s.keep_speed)),
        "discordMb" => (t("beta.discordMb"), format!("{} MB", s.discord_mb)),
        // the captions' and the updater's lines (phase 5: 2.0 uses them now, so a beta's own value is a choice)
        "subs" => (t("cap.show"), on_off(raw != "0")),
        "subsOrig" => (t("beta.subsOrig"), on_off(raw != "0")),
        "subsEn" => (t("beta.subsEn"), on_off(raw != "0")),
        "subSize" => (t("row.subSize"), opt(&["set.counter.o1", "grid.medium", "grid.large"], raw.parse::<usize>().unwrap_or(1).min(2))),
        "captionEngine" => (t("row.capEngine"), match raw.parse::<usize>().unwrap_or(0) { 1 => "Parakeet".into(), 2 => "Whisper".into(), _ => t("set.engineAuto") }),
        "captionLang" => {
            let i = fvcaptions::whisper::LANGUAGE_CODES.iter().position(|c| *c == raw.as_str()).unwrap_or(0);
            (t("row.spoken"), fvcaptions::whisper::LANGUAGE_NAMES.get(i).map(|n| n.to_string()).unwrap_or(raw))
        }
        "discordBurn" => (t("beta.discordBurn"), on_off(raw == "1")),
        "autoUpdate" => (t("row.autoUpdate"), on_off(raw != "0")),
        "fileTransition" => (t("set.crossfade"), on_off(raw.eq_ignore_ascii_case("Crossfade"))),
        "hide" | "topMenu" | "videoMenu" => (t(match item { "hide" => "beta.hide", "topMenu" => "beta.topMenu", _ => "beta.videoMenu" }), if raw.is_empty() { t("beta.usualSet") } else { t("beta.ownSet") }),
        k if k.starts_with("mouse.") => {
            let b = &k[6..];
            let name = match b {
                "back" => t("set.backBtn"),
                "forward" => t("set.fwdBtn"),
                "middle" => t("set.middleBtn"),
                "double" => t("set.doubleClick"),
                "click" => t("set.clickVideo"),
                other => other.to_string(),
            };
            let v = if b == "click" {
                opt(&["set.clickVideo.o0", "set.clickVideo.o1"], (raw != "play") as usize)
            } else {
                super::keys_ui::MOUSE_CHOICES.iter().find(|c| c.0 == raw).map(|c| fvlang::tr_from(&["mouse."], c.1).to_string()).unwrap_or(raw.clone())
            };
            (name, v)
        }
        k if k.starts_with("key.") => {
            let id = &k[4..];
            let a = crate::keys::ACTIONS.iter().find(|a| a.id == id).map(|a| a.label().to_string()).unwrap_or(id.to_string());
            (fvlang::tf("beta.keysOf", &[("action", &a)]), if raw.is_empty() { t("beta.usualKeys") } else { raw.replace(',', ", ") })
        }
        _ => (item.to_string(), raw),
    }
}

impl Viewer {
    /// WM_APP_SYSTEM 9: the beta's choices are waiting: open the card (once a start; another dialog first).
    pub(super) fn beta_card_open(&mut self, c: &mut Ctx) {
        if self.beta_card.is_some() || self.dialog.is_some() || c.ui.modal.is_some() {
            return;
        }
        let rows: Vec<BetaRow> = crate::settings::beta_choices()
            .into_iter()
            .map(|ch| {
                let (name, beta) = describe(&ch.item, &ch.beta);
                let (_, now) = describe(&ch.item, &ch.now);
                BetaRow { item: ch.item, name, beta, now, usual_2: ch.usual_2 }
            })
            // two values that read the same in words (2.0's own way of writing a value) are not a choice
            .filter(|r| r.beta != r.now)
            .collect();
        util::log(&format!("beta card: {} settings to choose: {}", rows.len(), rows.iter().map(|r| format!("{} [{} | {}]", r.item, r.beta, r.now)).collect::<Vec<_>>().join("; ")));
        if rows.is_empty() {
            // nothing left to choose (the words say the same): settle it, 1.x's values stay
            let _ = crate::settings::settle_beta(&[]);
            return;
        }
        let shown: Vec<(String, String)> = rows
            .iter()
            .map(|r| {
                let k = if r.usual_2 { "beta.valuesUsual" } else { "beta.values" };
                (r.name.clone(), fvlang::tf(k, &[("beta", &r.beta), ("now", &r.now)]))
            })
            .collect();
        let (card, switches) = c.ui.dialog_rows(fvlang::t("beta.title"), fvlang::t("beta.body"), &shown, &[(fvlang::t("beta.later"), BtnLook::Standard), (fvlang::t("btn.done"), BtnLook::Accent)]);
        self.beta_card = Some(BetaCard { card, rows: switches.into_iter().zip(rows.into_iter().map(|r| r.item)).collect() });
    }

    /// The card's answer: Done (button 1) keeps the switched-on settings from the beta; Ask me later / Esc keeps the
    /// list for the next start.
    pub(super) fn beta_card_answer(&mut self, c: &mut Ctx, card: Id, b: usize) -> bool {
        let Some(bc) = self.beta_card.as_ref().filter(|x| x.card == card) else { return false };
        let take: Vec<String> = bc.rows.iter().filter(|(id, _)| c.ui.alive(*id) && matches!(c.ui.n(*id).kind, Kind::Switch { on: true, .. })).map(|(_, item)| item.clone()).collect();
        self.beta_card = None;
        c.ui.close_dialog();
        if b != 1 {
            util::log("beta card: asked again next start");
            return true;
        }
        let refs: Vec<&str> = take.iter().map(|s| s.as_str()).collect();
        util::log(&format!("beta card: kept from the beta: {take:?}"));
        if let Some(mut ns) = crate::settings::settle_beta(&refs) {
            // where things were left in this window stays as it is now (the card never chooses those, and a change
            // made here may not be saved yet; phase 5 review)
            ns.volume = self.s.volume;
            ns.muted = self.s.muted;
            ns.maximized = self.s.maximized;
            ns.bounds = self.s.bounds;
            ns.mini_long = self.s.mini_long;
            ns.mini_left = self.s.mini_left;
            ns.mini_top = self.s.mini_top;
            ns.background_told = self.s.background_told;
            let old = std::mem::replace(&mut self.s, ns);
            self.apply_settings(c, &old);
            // (the other windows take it over at their next look)
        }
        // (READINESS S10: Done did nothing visible when the answer couldn't be written)
        else if !util::flag("--settings-quiet-old") {
            c.ui.toast(fvlang::t("toast.settingsNotSaved"), I_INFO);
        }
        true
    }

    pub fn t_beta_card_open(&mut self, c: &mut Ctx) {
        self.beta_card_open(c);
    }
    /// Tests: the card's rows (item, name, values line) and switches.
    pub fn t_beta_card(&self, ui: &Ui) -> Option<Vec<(String, bool)>> {
        let bc = self.beta_card.as_ref()?;
        Some(bc.rows.iter().map(|(id, item)| (item.clone(), matches!(ui.n(*id).kind, Kind::Switch { on: true, .. }))).collect())
    }
    pub fn t_beta_card_id(&self) -> Option<(Id, Vec<Id>)> {
        self.beta_card.as_ref().map(|b| (b.card, b.rows.iter().map(|r| r.0).collect()))
    }
}
