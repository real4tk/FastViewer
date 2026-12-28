// "Make a playable copy" (phase 5, 1.x 1.26 SoundFix.cs): the "Can't play" card of a file whose AAC sound lost its
// short description offers it; the copy is made on a thread (soundfix.rs), then shown. The original is untouched.
use super::*;
use std::sync::{Arc, Mutex};

pub(super) struct FixJob {
    pub src: PathBuf,
    pub ans: Arc<Mutex<Option<Result<PathBuf, String>>>>,
    /// Set when the window closes: the copy stops and its temp file goes (phase 5 review).
    pub stop: Arc<std::sync::atomic::AtomicBool>,
}

impl Viewer {
    pub(super) fn make_playable(&mut self, c: &mut Ctx) {
        let Some(p) = self.cur.clone() else { return };
        if self.fix.is_some() || self.job_busy(c) {
            return;
        }
        c.ui.toast(&fvlang::tf("fix.making", &[("name", &files::name(&p))]), I_INFO);
        let ans = Arc::new(Mutex::new(None));
        let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (a2, p2, s2) = (ans.clone(), p.clone(), stop.clone());
        let _ = std::thread::Builder::new().name("playable copy".into()).spawn(move || {
            let r = crate::soundfix::make_copy(&p2, &|_| {}, &|| s2.load(std::sync::atomic::Ordering::SeqCst));
            *a2.lock().unwrap() = Some(r);
        });
        util::log(&format!("playable copy: making one of {}", p.display()));
        self.fix = Some(FixJob { src: p, ans, stop });
    }

    /// The window is closing: a copy being made stops and is waited for (at most 3 s), so no temp file stays.
    pub(super) fn fix_close(&mut self) {
        let Some(f) = self.fix.take() else { return };
        f.stop.store(true, std::sync::atomic::Ordering::SeqCst);
        let t0 = std::time::Instant::now();
        while f.ans.lock().unwrap().is_none() && t0.elapsed().as_secs_f64() < 3.0 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        util::log("playable copy: stopped (the window closed)");
    }

    /// From jobs_tick: the copy is done (or failed).
    pub(super) fn fix_tick(&mut self, c: &mut Ctx) {
        let Some(r) = self.fix.as_ref().and_then(|f| f.ans.lock().unwrap().take()) else { return };
        let src = self.fix.take().map(|f| f.src).unwrap_or_default();
        match r {
            Ok(t) => {
                util::log(&format!("playable copy: made {}", t.display()));
                self.fix_last = Some(format!("made {}", t.display()));
                c.ui.toast(&fvlang::tf("fix.saved", &[("name", &files::name(&t))]), I_INFO);
                // straight to the copy, if the original is still the file on screen
                if self.cur.as_ref() == Some(&src) {
                    self.open(c, &t);
                }
            }
            Err(e) => {
                util::log(&format!("playable copy failed: {e}"));
                self.fix_last = Some(format!("failed: {e}"));
                c.ui.toast(&fvlang::tf("fix.failed", &[("e", &e)]), I_INFO);
            }
        }
    }

    /// Tests: the Info pane's shown rows, "label: value" joined with " ; ".
    pub fn t_info_rows(&self, ui: &Ui) -> String {
        let mut out = Vec::new();
        for (&id, &bx) in self.info_rows.iter().zip(self.info_boxes.iter()) {
            if !ui.alive(bx) || !ui.n(bx).shown {
                continue;
            }
            let label = ui.n(id).name.clone();
            let val = match &ui.n(id).kind {
                Kind::Label { text, .. } => text.replace('\u{200B}', ""),
                _ => String::new(),
            };
            out.push(format!("{label}: {val}"));
        }
        out.join(" ; ")
    }

    /// Tests: how the last playable copy ended; the card offers one.
    pub fn t_fix(&self) -> (Option<String>, bool) {
        (self.fix_last.clone(), self.failed_fix.is_some())
    }
    pub fn t_make_playable(&mut self, c: &mut Ctx) {
        self.make_playable(c);
    }
}
