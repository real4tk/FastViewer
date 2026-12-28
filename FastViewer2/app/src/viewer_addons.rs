// Add-ons on the card (phase 4c): 1.x's GetAddon. A feature asked for before its add-on is there offers the download
// ("Automatic captions need a one-time download of 190 MB. After that they work without internet." + Download); the
// card then shows "Downloading... 12% (23 MB of 190 MB)", a filling line and Cancel, and once it is there carries on
// with what was asked. The same download serves Settings' add-on rows (viewer_settings.rs).
use super::*;
use super::capjob::Then;
use super::editor::CardAct;
use crate::addon_dl;
use fvcaptions::AddonId;

pub(super) struct Getting {
    pub dl: addon_dl::Download,
    /// What runs once it is there (None: asked for in Settings).
    pub then: Option<Then>,
    /// The file it was asked for (the follow-up only runs while that file is still on screen).
    pub file: Option<PathBuf>,
    /// The card shows its progress.
    pub on_card: bool,
}

/// The add-on root and the tests' local copies.
pub(super) fn addon_source() -> Option<PathBuf> {
    util::arg("--addon-source").map(PathBuf::from)
}

impl Viewer {
    /// "... need a one-time download of N MB. ..." + Download (1.x's GetAddon).
    pub(super) fn addon_offer(&mut self, c: &mut Ctx, a: AddonId, then: Then) {
        if self.cap.getting.is_some() {
            c.ui.toast(fvlang::t("addon.stillDownloading"), I_INFO);
            return;
        }
        let d = addon_dl::def(a);
        let (needs, caution) = match then {
            Then::Make => (fvlang::t("addon.capsNeed"), fvlang::t("addon.capsAfter")),
            Then::Translate => (fvlang::t("addon.translateNeed"), fvlang::t("addon.translateAfter")),
            Then::Smooth(_) => (fvlang::t("addon.smoothNeed"), fvlang::t("addon.translateAfter")),
            Then::Word => (fvlang::t("addon.wordNeed"), fvlang::t("addon.translateAfter")),
        };
        let needs = if a == AddonId::Translate { fvlang::t("addon.translateNeed") } else { needs };
        let msg = fvlang::tf("addon.needs", &[("needs", &needs.to_string()), ("size", &(addon_dl::megabytes(d.size())).to_string()), ("caution", &caution.to_string())]);
        // (an older dictionary is there: 1.34 says so too)
        let msg = if a == AddonId::Dictionary && super::captions::cap_config().addons.outdated(a) { fvlang::tf("addon.wordUpdate", &[("size", &addon_dl::megabytes(d.size()).to_string())]) } else { msg };
        self.cap.offer = Some((a, then));
        self.card_show(c.ui, &msg, None, &[(fvlang::t("addon.download"), CardAct::Get), (fvlang::t("addon.notNow"), CardAct::Close)], anim::now() + 12.0);
    }

    /// Download pressed on the card.
    pub(super) fn addon_get(&mut self, c: &mut Ctx) {
        let Some((a, then)) = self.cap.offer.take() else { return };
        self.addon_start(c, a, Some(then), true);
    }

    /// Starts a download (the card, or a Settings row when `on_card` is false).
    pub(super) fn addon_start(&mut self, c: &mut Ctx, a: AddonId, then: Option<Then>, on_card: bool) {
        if self.cap.getting.is_some() {
            return;
        }
        let cfg = super::captions::cap_config();
        util::log(&format!("add-on {}: download starts into {}", a.folder(), cfg.addons.dir(a).display()));
        if a == AddonId::Dictionary {
            crate::dict::stop(); // (an update replaces the running one)
        }
        let dl = addon_dl::start(a, cfg.addons, addon_source());
        let total = dl.total;
        self.cap.getting = Some(Getting { dl, then, file: self.cur.clone(), on_card });
        if on_card {
            self.card_show(c.ui, &fvlang::tf("addon.progress0", &[("total", &(addon_dl::megabytes(total)).to_string())]), Some(0.0), &[(fvlang::t("trim.cancel"), CardAct::Cancel)], 0.0);
        }
        self.settings_addons_sync(c.ui);
    }

    /// 10 times a second while downloading: the card follows; when done the feature carries on.
    pub(super) fn addon_tick(&mut self, c: &mut Ctx) {
        let Some(g) = self.cap.getting.as_ref() else { return };
        match g.dl.finished() {
            None => {
                let (n, t) = (g.dl.loaded.load(std::sync::atomic::Ordering::Relaxed), g.dl.total);
                let part = if t > 0 { (n as f64 / t as f64).min(1.0) } else { 0.0 };
                if g.on_card {
                    if let Some(card) = &self.ed.card {
                        c.ui.set_text(card.label, &fvlang::tf("addon.progress", &[("pct", &((part * 100.0) as u32).to_string()), ("done", &(addon_dl::megabytes(n)).to_string()), ("total", &(addon_dl::megabytes(t)).to_string())]));
                        c.ui.set_progress(card.bar, Some(part as f32));
                    }
                }
                self.settings_addons_progress(c.ui, part as f32);
            }
            Some(r) => {
                let g = self.cap.getting.take().unwrap();
                let id = g.dl.id;
                self.settings_addons_sync(c.ui);
                match r {
                    Ok(()) => {
                        if g.on_card {
                            self.card_close(c.ui);
                        }
                        // carry on with what was asked, if its file is still the one on screen
                        if let (Some(then), true) = (g.then, g.file.is_some() && g.file == self.cur) {
                            match then {
                                Then::Make => self.caps_make(c),
                                Then::Translate => self.caps_translate(c),
                                Then::Smooth(n) => self.smooth_make(c, n),
                                Then::Word => self.words_open_wanted(c),
                            }
                        } else if g.on_card {
                            c.ui.toast(&fvlang::tf("addon.ready", &[("name", &fvlang::message(id.title()))]), I_DONE);
                        }
                    }
                    Err(e) if e.is_empty() => {
                        if g.on_card {
                            self.card_show(c.ui, fvlang::t("addon.cancelled"), None, &[], anim::now() + 4.0);
                        }
                    }
                    Err(e) => {
                        if g.on_card {
                            self.card_error(c.ui, &e);
                        } else {
                            self.cap.addon_error = Some((id, e));
                            self.settings_addons_sync(c.ui);
                        }
                    }
                }
            }
        }
    }

    /// Cancel on the card while downloading. True if there was a download.
    pub(super) fn addon_cancel(&mut self, c: &mut Ctx) -> bool {
        let Some(g) = self.cap.getting.as_ref() else { return false };
        g.dl.cancel();
        if g.on_card {
            if let Some(k) = &self.ed.card {
                c.ui.set_text(k.label, fvlang::t("card.canceling"));
            }
        }
        true
    }

    /// The window closes: a download stops (no ".part" left).
    pub(super) fn addon_close(&mut self) {
        if let Some(g) = self.cap.getting.take() {
            g.dl.stop_and_wait();
        }
    }

    // ------------------------------------------------------------------ Settings' add-on rows

    /// A row's button: Download / Cancel / Remove.
    pub(super) fn addon_press(&mut self, c: &mut Ctx, a: AddonId) {
        if let Some(g) = &self.cap.getting {
            if g.dl.id == a {
                g.dl.cancel();
            } else {
                c.ui.toast(fvlang::t("addon.stillDownloading"), I_INFO);
            }
            return;
        }
        self.cap.addon_error = None;
        let addons = super::captions::cap_config().addons;
        if addons.installed(a) {
            return self.addon_remove(c, a);
        }
        self.addon_start(c, a, None, false);
    }

    /// Remove: the add-on's folder to the Recycle Bin.
    pub(super) fn addon_remove(&mut self, c: &mut Ctx, a: AddonId) {
        let addons = super::captions::cap_config().addons;
        {
            if self.cap.job.is_some() {
                c.ui.toast(fvlang::t("addon.capsBusy"), I_INFO);
                return;
            }
            // only what FastViewer downloaded into its own folder (1.x's Remove); to the Recycle Bin
            let dir = addons.dir(a);
            if a == AddonId::Dictionary {
                crate::dict::stop();
            } else if a == AddonId::Translate {
                crate::dict::stop_translator();
            }
            // (no bin there: it goes for good, it can be downloaded again)
            let gone = match crate::shell::recycle(&dir, HWND(self.hwnd as _)) {
                Err(e) if e.code() == crate::shell::NO_BIN => std::fs::remove_dir_all(&dir).map_err(|e| e.to_string()),
                r => r.map_err(|e| e.to_string()),
            };
            match gone {
                Ok(()) => util::log(&format!("add-on {}: removed", a.folder())),
                Err(e) => c.ui.toast(&fvlang::tf("addon.couldntRemove", &[("e", &e.to_string())]), I_INFO),
            }
            self.settings_addons_sync(c.ui);
        }
    }

    /// The rows show the add-ons as they are now (a download started or ended).
    pub(super) fn settings_addons_sync(&mut self, ui: &mut Ui) {
        if self.settings_page.is_some() && !self.set.addon_rows.is_empty() {
            self.rebuild_settings(ui);
        }
    }

    /// The downloading row's words and line follow.
    pub(super) fn settings_addons_progress(&mut self, ui: &mut Ui, part: f32) {
        let Some(g) = self.cap.getting.as_ref() else { return };
        let words = fvlang::tf("info.of", &[("i", &(addon_dl::megabytes(g.dl.loaded.load(std::sync::atomic::Ordering::Relaxed))).to_string()), ("n", &(addon_dl::megabytes(g.dl.total)).to_string())]);
        for (a, st, bar) in self.set.addon_rows.clone() {
            if a == g.dl.id && ui.alive(st) {
                ui.set_text(st, &words);
                if ui.alive(bar) {
                    ui.set_progress(bar, Some(part));
                }
            }
        }
    }

    // ------------------------------------------------------------------ tests
    pub fn t_addon_offer(&self) -> Option<AddonId> {
        self.cap.offer.map(|o| o.0)
    }
    pub fn t_addon_get(&mut self, c: &mut Ctx) {
        self.addon_get(c);
    }
    pub fn t_addon_busy(&self) -> bool {
        self.cap.getting.is_some()
    }
}
