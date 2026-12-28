// Phase 4d: what a window shows of FastViewer2-system (system.rs does the work on worker threads and posts
// WM_APP_SYSTEM): the update card (1.x's update toast: "FastViewer 2.0.1 is available." Update now / What's new /
// Not now, then the download with a filling line and Cancel), "FastViewer closed unexpectedly last time." with Copy
// error report, the report on the clipboard, notes from Default app, and the welcome screen's default-viewer offer.
use super::editor::CardAct;
use super::settings_ui::Page;
use super::*;
use crate::system::{self as sys, Up};

impl Viewer {
    /// WM_APP_SYSTEM (wParam: see system::post).
    pub(super) fn system_msg(&mut self, c: &mut Ctx, what: usize) {
        let me = self.hwnd as isize;
        match what {
            0 => self.update_follow(c),
            1 => {
                if !self.card_busy() {
                    self.card_show(c.ui, fvlang::t("about.closedLast"), None, &[(fvlang::t("about.copyErrorReport"), CardAct::CopyReport), (fvlang::t("btn.ok"), CardAct::Close)], 0.0);
                }
            }
            9 => self.beta_card_open(c),
            10 => self.update_texts(c.ui),
            2 => {
                if let Some(t) = sys::take_clip(me) {
                    crate::textbox::clipboard_set(&t);
                    c.ui.toast(fvlang::t("about.copiedMsg"), I_DONE);
                }
            }
            3 => {
                if self.settings_page.is_some() && self.set.cur == Page::DefaultApp {
                    self.rebuild_settings(c.ui);
                }
                if self.welcome.is_some() {
                    self.rebuild_welcome(c);
                }
            }
            _ => {
                for t in sys::take_notes(me) {
                    if self.card_busy() {
                        c.ui.toast(&t, I_INFO);
                    } else {
                        self.card_show(c.ui, &t, None, &[(fvlang::t("btn.ok"), CardAct::Close)], anim::now() + 12.0);
                    }
                }
            }
        }
    }

    /// A job (save, captions, an add-on download) has the card: the updater says its things as a toast meanwhile.
    pub(super) fn card_busy(&self) -> bool {
        self.ed.job.is_some() || self.cap.job.is_some() || self.cap.getting.is_some() || self.copy_running()
    }

    /// The updater changed: the card follows (and Settings > Updates when it is open).
    fn update_follow(&mut self, c: &mut Ctx) {
        if let Some(t) = sys::take_checked() {
            // 1.x's line (.NET ticks of local time), so 1.x and 2.0 share the once-a-day rhythm
            self.s.set_line("lastUpdateCheck", &fvsystem::update::unix_to_ticks(t).to_string());
            self.save();
        }
        let (_, up) = sys::state();
        let now = anim::now();
        let busy = self.card_busy();
        util::log(&format!("update card: {}", up_words(&up)));
        match up {
            Up::Idle | Up::Checking { manual: false } | Up::Latest { manual: false } | Up::Failed { manual: false, .. } => {}
            Up::Checking { manual: true } => {
                if !busy {
                    self.card_show(c.ui, fvlang::t("upd.checking"), None, &[], 0.0);
                }
            }
            Up::Latest { manual: true } => {
                let t = fvlang::tf("upd.latest", &[("v", &(sys::VERSION).to_string())]);
                if busy {
                    c.ui.toast(&t, I_DONE);
                } else {
                    self.card_show(c.ui, &t, None, &[], now + 4.0);
                }
            }
            Up::Failed { text, manual: true, .. } => {
                if busy {
                    c.ui.toast(&text, I_INFO);
                } else {
                    self.card_show(c.ui, &text, None, &[(fvlang::t("btn.ok"), CardAct::Close)], now + 8.0);
                }
            }
            Up::Offer(rel) => {
                let v = rel.version.short();
                let t = if rel.prerelease { fvlang::tf("upd.offerTest", &[("v", &v.to_string())]) } else { fvlang::tf("upd.offer", &[("v", &v.to_string())]) };
                if busy {
                    c.ui.toast(&fvlang::tf("upd.where", &[("t", &t.to_string())]), I_INFO);
                } else {
                    let mut btns = vec![(fvlang::t("upd.now"), CardAct::Update)];
                    if !rel.page_url.is_empty() {
                        btns.push((fvlang::t("upd.whatsNew"), CardAct::WhatsNew));
                    }
                    btns.push((fvlang::t("addon.notNow"), CardAct::Close));
                    self.card_show(c.ui, &t, None, &btns, 0.0);
                }
            }
            Up::Downloading { version, part } => {
                self.card_show(c.ui, &fvlang::tf("upd.downloadingDesc", &[("version", &version.to_string()), ("pct", &((part * 100.0) as u32).to_string())]), Some(part), &[(fvlang::t("trim.cancel"), CardAct::UpdateCancel)], 0.0);
            }
            Up::Downloaded { version } if sys::jobs_running() => {
                // (every window closes for it: a job in another one finishes first; asked again every second)
                self.card_show(c.ui, &fvlang::tf("upd.startingDesc", &[("version", &version.to_string())]), Some(1.0), &[], 0.0);
                if !std::mem::replace(&mut self.job_wait_said, true) {
                    c.ui.toast(fvlang::t("upd.waitJob"), I_INFO);
                }
            }
            Up::Downloaded { version } => {
                self.card_show(c.ui, &fvlang::tf("upd.startingDesc", &[("version", &version.to_string())]), Some(1.0), &[], 0.0);
                // what this window has goes to disk first (the new version reads the same files)
                self.save();
                self.finish_turn_saves(c);
                sys::install_and_start(self.cur.clone());
            }
            Up::Starting { version } => {
                self.card_show(c.ui, &fvlang::tf("upd.startingDesc", &[("version", &version.to_string())]), Some(1.0), &[], 0.0);
            }
            Up::Error(t) => self.card_error(c.ui, &t),
        }
        if self.settings_page.is_some() && self.set.cur == Page::Updates {
            self.rebuild_settings(c.ui);
        }
    }

    /// "Update now" (the card or Settings > Updates).
    pub fn update_now(&mut self, c: &mut Ctx) {
        if let Up::Offer(rel) = sys::state().1 {
            self.job_wait_said = false;
            if self.card_busy() || sys::jobs_running() {
                c.ui.toast(fvlang::t("upd.waitJob"), I_INFO);
                return;
            }
            sys::download(self.hwnd as isize, rel);
        }
    }

    /// The card's buttons that belong to the updater / the error report.
    pub(super) fn system_card(&mut self, c: &mut Ctx, act: CardAct) {
        match act {
            CardAct::Update => self.update_now(c),
            CardAct::WhatsNew => {
                if let Up::Offer(rel) = sys::state().1 {
                    if self.test.is_some() {
                        util::log(&format!("update: would open {}", rel.page_url));
                    } else {
                        crate::shell::open_link(&rel.page_url);
                    }
                }
            }
            CardAct::UpdateCancel => {
                sys::cancel_download();
                if let Some(k) = &self.ed.card {
                    c.ui.set_text(k.label, fvlang::t("upd.cancelling"));
                }
            }
            CardAct::CopyReport => {
                sys::copy_report(self.hwnd as isize);
                self.card_close(c.ui);
            }
            CardAct::GoBack => {
                if sys::jobs_running() {
                    c.ui.toast(fvlang::t("upd.waitJob"), I_INFO);
                    return;
                }
                self.card_close(c.ui);
                self.save();
                self.finish_turn_saves(c);
                sys::go_back(self.hwnd as isize, self.cur.clone());
            }
            _ => {}
        }
    }

    /// Settings > Updates > Go back: asked once on the card.
    pub(super) fn go_back_ask(&mut self, c: &mut Ctx) {
        let Some(one) = sys::kept_1x() else { return };
        let v1 = sys::kept_1x_version(&one);
        self.card_show(c.ui, &fvlang::tf("upd.goingBack", &[("v1", &v1.to_string())]), None, &[(fvlang::t("upd.goBack"), CardAct::GoBack), (fvlang::t("trim.cancel"), CardAct::Close)], 0.0);
    }

    /// The welcome screen's "Make FastViewer my default viewer" (1.x Welcome.cs): adds FastViewer to Windows' lists and
    /// opens Default apps with the hint (Windows lets only the user choose the default).
    pub(super) fn make_default(&mut self) {
        sys::assoc_add(self.hwnd as isize, true);
    }

    /// Should the welcome screen offer it? (only once it is known that FastViewer isn't the default viewer)
    pub(super) fn offer_default(&self) -> bool {
        sys::is_default_viewer(self.hwnd as isize) == Some(false)
    }

    /// Tests: Settings > Updates > Go back, the card asked and answered (phase 5's 1.33 <-> 2.0 path test).
    pub fn t_go_back(&mut self, c: &mut Ctx) -> bool {
        if sys::kept_1x().is_none() {
            return false;
        }
        self.go_back_ask(c);
        self.system_card(c, CardAct::GoBack);
        true
    }

    pub fn t_update_state(&self) -> String {
        up_words(&sys::state().1)
    }
}

fn up_words(u: &Up) -> String {
    match u {
        Up::Idle => "idle".into(),
        Up::Checking { manual } => format!("checking (manual {manual})"),
        Up::Latest { manual } => format!("latest (manual {manual})"),
        Up::Offer(r) => format!("offer {} (pre-release {}, failed before {})", r.version.short(), r.prerelease, r.failed_before),
        Up::Failed { text, manual, retry } => format!("failed (manual {manual}, retry {retry}): {text}"),
        Up::Downloading { version, part } => format!("downloading {version} {:.0}%", part * 100.0),
        Up::Downloaded { version } => format!("downloaded {version}"),
        Up::Starting { version } => format!("starting {version}"),
        Up::Error(t) => format!("error: {t}"),
    }
}
