// "Make smoother" (phase 4c chat 2; 1.x Tools.cs SmoothVideo / Smooth.Make): the video's frames x2 or x4, made by RIFE
// on the graphics card (the user's FrameBoost tools or 1.x's "Smooth" add-on folder: fvcaptions::smooth::rife_dir),
// saved next to the original as "<name>_<fps>fps.mp4" with the original's dates minus 10 ms. Runs as a caption job
// (one job at a time, the card with the step, a filling line and Cancel). The menu row is 1.x's: "Make smoother" with
// two filled buttons 2x / 4x (keys 2 / Enter and 4). HDR (HLG / PQ) is first turned into normal colours by the engine
// (a Compatible copy at a high bitrate, in the job's work folder), as 1.x's ffmpeg tone mapping did; else the frames
// came out flat and pale. Tests: `--save-to <folder>` instead of next to the original; `--smooth-as-hdr` sends any
// video through the HDR step; `--no-hdr-step` is the control (an HDR video read as it is: pale, the test FAILS).
use super::*;
use super::capjob::CapKind;
use super::editor::CardAct;

pub(super) const M_SMOOTH: u32 = 1310; // + 2 / + 4

impl Viewer {
    /// The video menu's row (1.x SmoothMenuItems).
    pub(super) fn smooth_row(&self, icon: char, label: &str) -> MenuItem {
        MenuItem::pair(icon, label, &[(M_SMOOTH + 2, "2x"), (M_SMOOTH + 4, "4x")])
    }

    pub fn t_smooth_make(&mut self, c: &mut Ctx, times: u32) {
        self.smooth_make(c, times)
    }

    pub(super) fn smooth_make(&mut self, c: &mut Ctx, times: u32) {
        let failed = self.cur.as_ref().and_then(|p| self.slots.get(p)).map(|s| s.failed.is_some()).unwrap_or(false);
        let Some(video) = self.cur.clone().filter(|_| self.is_av() && !self.is_song() && !failed) else { return };
        if self.vid.player.as_ref().is_some_and(|p| p.audio_only()) {
            return;
        }
        if self.any_job_busy(c) {
            return;
        }
        // (tests: `--no-own-rife` hides the user's own RIFE, so the add-on is offered)
        let own = if util::flag("--no-own-rife") { None } else { fvcaptions::smooth::rife_dir() };
        if own.is_none() && !super::captions::cap_config().addons.installed(fvcaptions::AddonId::Smooth) {
            // 1.x's GetAddon: the one-time download of RIFE (and ffmpeg.exe, for 1.x), then it carries on
            self.addon_offer(c, fvcaptions::AddonId::Smooth, super::capjob::Then::Smooth(times));
            return;
        }
        if self.vid.player.as_ref().is_some_and(|p| p.playing()) {
            self.toggle_play(c);
        }
        let mut job = fvcaptions::smooth::SmoothJob::new(&video, times);
        if let Some(d) = util::arg("--save-to") {
            job.folder = Some(PathBuf::from(d));
        }
        // (HDR or not is read on the job's thread: reading the file here could hold the window up)
        if !util::flag("--no-hdr-step") {
            if let Some(d) = crate::mf::dev() {
                fvengine::mf::share_device(&d.d3d);
            }
            job.prepare_step = fvlang::t("smooth.hdrStep").into();
            let src = video.clone();
            let as_hdr = util::flag("--smooth-as-hdr");
            job.prepare = Some(Box::new(move |dir: &Path, cancel: &std::sync::atomic::AtomicBool, progress: &mut dyn FnMut(f64)| {
                let hdr = fvengine::probe::probe(&src, false).ok().and_then(|i| i.video).is_some_and(|v| v.hdr);
                util::log(&format!("smooth: hdr {hdr}"));
                if !hdr && !as_hdr {
                    return Ok(src.clone()); // (not HDR: the video itself, nothing to prepare)
                }
                let dst = dir.join("normal colours.mp4");
                let mut j = fvengine::VideoJob::new(&src, &dst, fvengine::Goal::Compatible);
                // plenty of bits: RIFE and the final encode come after this one
                let src_rate = fvengine::probe::probe(&src, false).ok().and_then(|i| i.video).map(|v| v.bitrate).unwrap_or(0.0);
                j.video_bitrate = (src_rate * 2.0).clamp(20e6, 120e6) as u32;
                let h = fvengine::start(fvengine::Job::Video(j), |_| {});
                while !h.finished() {
                    if cancel.load(std::sync::atomic::Ordering::Relaxed) {
                        h.cancel();
                    }
                    progress(h.progress().0);
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
                match h.wait() {
                    Ok(_) => Ok(dst),
                    Err(fvengine::Error::Cancelled) => Err(fvcaptions::CANCELLED.to_string()),
                    Err(e) => Err(fvlang::tf("smooth.hdrFailed", &[("e", &e.to_string())])),
                }
            }));
        }
        util::log(&format!("smooth: {times}x {}", files::name(&video)));
        let what = if times == 4 { fvlang::t("smooth.making4") } else { fvlang::t("smooth.making2") };
        self.cap_start_job(c, fvcaptions::Job::Smooth(job), CapKind::Smooth, video, what);
    }

    /// The job's end (from caps_tick).
    pub(super) fn smooth_done(&mut self, c: &mut Ctx, sm: fvcaptions::smooth::Smoothed, took: f64) {
        util::log(&format!("smooth: done in {took:.1} s: {} ({:.3} fps, {} frames): {}", sm.path.display(), sm.fps, sm.frames, sm.how));
        self.cap.t_last = Some(format!("smoothed: {}", sm.path.display()));
        self.ed.last = Some(sm.path.clone());
        self.card_show(c.ui, &fvlang::tf("card.saved", &[("name", &(super::editor::card_name(&sm.path)).to_string())]), None, &[(fvlang::t("smooth.open"), CardAct::Open), (fvlang::t("card.showInFolder"), CardAct::Show)], anim::now() + 10.0);
    }

    /// "Open it" on the card: the new video in the viewer.
    pub(super) fn smooth_open(&mut self, c: &mut Ctx) {
        if let Some(p) = self.ed.last.clone().filter(|p| p.is_file()) {
            self.card_close(c.ui);
            self.go_path(c, p);
        }
    }
}

impl Viewer {
    pub fn t_video_menu(&mut self, c: &mut Ctx) {
        self.video_menu(c);
    }
}

impl Viewer {
    /// The lines shown for the file now (tests: capmeasure).
    pub fn t_subs_cues(&self) -> Vec<fvcaptions::Cue> {
        self.cap.track.as_ref().map(|t| t.cues().to_vec()).unwrap_or_default()
    }
}

impl Viewer {
    /// Tests (skipwheel): the skip buttons' rects and labels, and the two settings.
    pub fn t_skip_btns(&self, ui: &Ui) -> Vec<(crate::util::Rect, String)> {
        [self.ch.vskipb, self.ch.vskipf]
            .iter()
            .flatten()
            .filter(|&&b| ui.alive(b))
            .map(|&b| {
                let l = match &ui.n(b).kind {
                    Kind::Button { label, .. } => label.trim_start_matches('\u{1}').to_string(),
                    _ => String::new(),
                };
                (ui.n(b).rect, l)
            })
            .collect()
    }
    pub fn t_skip_secs(&self) -> (u32, u32) {
        (self.s.skip_back, self.s.skip_forward)
    }
}

impl Viewer {
    pub fn t_stage(&self) -> crate::ui::Id {
        self.stage
    }
}
