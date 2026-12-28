// Save as: a copy of the file under another name (code review, 21 Dec 2026). Until then the file was copied straight
// over the chosen one on the window's thread: a copy that broke off (disk full, network gone) had already cost the old
// file, and the window stood still until it was done. Now a worker copies to "<name>.fvcopy.tmp" beside the target and
// the names are swapped at the end (shell::copy_beside); the card shows how far it is when it takes a moment.
use super::*;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicU64, Ordering},
};

pub(super) struct CopyJob {
    pub dst: PathBuf,
    t0: f64,
    total: u64,
    done: Arc<AtomicU64>,
    stop: Arc<AtomicBool>,
    ans: Arc<Mutex<Option<Result<(), String>>>>,
    /// Its card while it shows: another card (Undo after a delete, a download's question) is never taken away.
    card: Option<Id>,
}

/// The one copy that may run (filled by the save window's answer, which comes outside the viewer).
pub(super) type CopySlot = Arc<Mutex<Option<CopyJob>>>;

impl Viewer {
    pub(super) fn save_as(&mut self, c: &mut Ctx, p: PathBuf) {
        if let Some(j) = self.ed.copy.lock().unwrap().as_ref() {
            c.ui.toast(&fvlang::tf("card.oneAtATime", &[("what", &fvlang::tf("card.savingDots", &[("name", &editor::card_name(&j.dst))]))]), I_INFO);
            return;
        }
        let slot = self.ed.copy.clone();
        c.acts.push(Act::Call(Box::new(move |h| {
            let Some(to) = shell::save_as_ask(&p, h) else { return };
            if editor::same_file(&to, &p) {
                return; // onto itself: nothing to do
            }
            let job = CopyJob {
                dst: to.clone(),
                t0: anim::now(),
                total: std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0),
                done: Arc::default(),
                stop: Arc::default(),
                ans: Arc::default(),
                card: None,
            };
            let (done, stop, ans, hwnd) = (job.done.clone(), job.stop.clone(), job.ans.clone(), h.0 as isize);
            let (a2, work) = (ans.clone(), move || {
                let r = if util::flag("--save-as-old") { std::fs::copy(&p, &to).map(|_| ()).map_err(|e| e.to_string()) } else { shell::copy_beside(&p, &to, &done, &stop) };
                *ans.lock().unwrap() = Some(r);
                // (the window looks at once)
                unsafe {
                    let _ = PostMessageW(Some(HWND(hwnd as _)), crate::app::WM_APP_NOTE, WPARAM(0), LPARAM(0));
                }
            });
            if util::flag("--save-as-old") {
                work(); // the old way, on the window's thread (the tests' control)
            } else if std::thread::Builder::new().name("saveas".into()).spawn(work).is_err() {
                *a2.lock().unwrap() = Some(Err("couldn't start a thread".into()));
            }
            *slot.lock().unwrap() = Some(job);
        })));
    }

    pub(super) fn copy_running(&self) -> bool {
        self.ed.copy.lock().unwrap().is_some()
    }

    /// Cancel on the card: true = it was the copy's.
    pub(super) fn copy_cancel(&mut self) -> bool {
        let shown = self.ed.card.as_ref().map(|k| k.id);
        match self.ed.copy.lock().unwrap().as_ref() {
            Some(j) if shown.is_some() && j.card == shown => {
                j.stop.store(true, Ordering::SeqCst);
                true
            }
            _ => false,
        }
    }

    /// From jobs_tick: the card follows; a finished copy is told.
    pub(super) fn copy_tick(&mut self, c: &mut Ctx) {
        let slot = self.ed.copy.clone();
        let mut g = slot.lock().unwrap();
        let Some(j) = g.as_mut() else { return };
        // (another job, an update or a download has the card: this one says its end as a toast)
        let taken = self.ed.job.is_some() || self.cap.job.is_some() || self.cap.getting.is_some() || self.ed.card.as_ref().is_some_and(|k| c.ui.alive(k.id) && Some(k.id) != j.card);
        let r = j.ans.lock().unwrap().take();
        let Some(r) = r else {
            let part = if j.total > 0 { (j.done.load(Ordering::Relaxed) as f64 / j.total as f64).min(1.0) } else { 0.0 };
            if !taken && anim::now() - j.t0 > 0.3 && !j.stop.load(Ordering::Relaxed) {
                let what = fvlang::tf("card.savingDots", &[("name", &editor::card_name(&j.dst))]);
                let text = fvlang::tf("card.progress", &[("what", &what), ("pct", &fvlang::fmt::percent((part * 100.0).floor()))]);
                self.card_show(c.ui, &text, Some(part as f32), &[(fvlang::t("card.cancel"), editor::CardAct::Cancel)], 0.0);
                j.card = self.ed.card.as_ref().map(|k| k.id);
            }
            return;
        };
        let j = g.take().unwrap();
        drop(g);
        let name = editor::card_name(&j.dst);
        match r {
            Ok(()) => {
                util::log(&format!("saved a copy as {}", j.dst.display()));
                let text = fvlang::tf("card.saved", &[("name", &name)]);
                if taken {
                    c.ui.toast(&text, I_DONE);
                } else {
                    self.ed.last = Some(j.dst);
                    self.card_show(c.ui, &text, None, &[(fvlang::t("card.showInFolder"), editor::CardAct::Show), (fvlang::t("btn.ok"), editor::CardAct::Close)], anim::now() + 6.0);
                }
            }
            Err(e) if j.stop.load(Ordering::SeqCst) => {
                util::log(&format!("save as canceled ({e})"));
                if !taken {
                    self.card_show(c.ui, fvlang::t("card.canceled"), None, &[], anim::now() + 3.0);
                }
            }
            Err(e) => {
                util::log(&format!("save as failed: {e}"));
                let text = fvlang::tf("toast.cantSave", &[("why", &fvlang::lower_first(&fvlang::message(&e)))]);
                if taken { c.ui.toast(&text, I_INFO) } else { self.card_error(c.ui, &text) }
            }
        }
    }

    /// The window is closing: a copy still running is finished first (it was asked for; until now closing waited for
    /// it too).
    pub(super) fn copy_close(&mut self) {
        let Some(j) = self.ed.copy.lock().unwrap().take() else { return };
        while j.ans.lock().unwrap().is_none() {
            std::thread::sleep(std::time::Duration::from_millis(30));
        }
    }
}
