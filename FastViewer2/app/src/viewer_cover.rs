// Change cover (MP3), phase 4c chat 2: 1.x's Audio.cs ChangeCover / ChangeCoverTo / CoverDone in 2.0. The video
// "..." menu and the right-click menu of a song: "Change cover..." -> pick a picture -> "Saving the cover of X..." ->
// the JPEG and the checked copy are made on a thread of their own (cover.rs); then the players let go of the song,
// the copy is swapped in on another thread (two renames, creation time kept, date + 10 ms), Windows' thumbnails are
// made again, and the song is shown again where it was (playing if it was) with the new cover: "Cover saved to X.".
// A failure leaves the song as it was: "Couldn't save the cover of X: ...". Other formats: 1.x's "Changing the cover
// works for MP3 files for now.". Tests: `--cover-from <picture>` (no dialog), `--test cover`.
use super::*;

pub(super) struct CoverSave {
    pub p: PathBuf,
    /// 0 = making the copy, 1 = swapping it in
    pub stage: u8,
    pub ans: Arc<Mutex<Option<Result<PathBuf, String>>>>,
    pub at: Option<(f64, bool)>,
}

const I_COVER: char = '\u{E8D6}';

impl Viewer {
    pub(super) fn change_cover(&mut self, c: &mut Ctx) {
        let Some(p) = self.cur.clone() else { return };
        if files::media_of(&p) != Some(Media::Music) {
            return;
        }
        if !p.extension().map(|e| e.eq_ignore_ascii_case("mp3")).unwrap_or(false) {
            c.ui.toast(fvlang::t("cover.mp3Only"), I_COVER);
            return;
        }
        if self.cover.is_some() {
            c.ui.toast(fvlang::t("cover.busy"), I_INFO);
            return;
        }
        if self.job_busy(c) {
            return;
        }
        let pic = match util::arg("--cover-from") {
            Some(f) => Some(PathBuf::from(f)),
            None => shell::open_picture(HWND(self.hwnd as _)),
        };
        let Some(pic) = pic else { return };
        self.cover_to(c, &p, &pic);
    }

    fn cover_to(&mut self, c: &mut Ctx, p: &Path, pic: &Path) {
        let name = files::name(p);
        c.ui.toast(&fvlang::tf("cover.saving", &[("name", &name.to_string())]), I_COVER);
        let ans = Arc::new(Mutex::new(None));
        let (a2, p2, pic2) = (ans.clone(), p.to_path_buf(), pic.to_path_buf());
        let _ = std::thread::Builder::new().name("cover".into()).spawn(move || {
            let r = crate::cover::cover_jpeg(&pic2).map_err(|e| fvlang::tf("cover.couldntRead", &[("e", &util::why(&e.to_string()))])).and_then(|jpeg| crate::cover::write_mp3_cover(&p2, &jpeg).map_err(|e| fvlang::tf("cover.couldntSave", &[("name", &(files::name(&p2)).to_string()), ("e", &util::why(&e.to_string()))])));
            *a2.lock().unwrap() = Some(r);
        });
        self.cover = Some(CoverSave { p: p.to_path_buf(), stage: 0, ans, at: None });
        util::log(&format!("cover: making the copy of {name} with {}", pic.display()));
    }

    /// From jobs_tick: a step of the cover save finished.
    pub(super) fn cover_tick(&mut self, c: &mut Ctx) {
        let Some(cs) = self.cover.as_ref() else { return };
        let Some(r) = cs.ans.lock().unwrap().take() else { return };
        let mut cs = self.cover.take().unwrap();
        let p = cs.p.clone();
        let name = files::name(&p);
        if cs.stage == 0 {
            let tmp = match r {
                Ok(t) => t,
                Err(e) => return self.cover_done(c, &p, Err(e)),
            };
            // every player holding the song lets go of it (Windows won't swap a file that's open)
            cs.at = self.vid.player.as_ref().filter(|_| self.vid.file.as_deref() == Some(p.as_path())).map(|pl| (pl.position(), pl.playing()));
            let t0 = anim::now();
            self.let_go_of(c, &p);
            util::log(&format!("cover: players let go in {:.0} ms", (anim::now() - t0) * 1000.0));
            self.replacing = Some(p.clone());
            let ans = Arc::new(Mutex::new(None));
            let (a2, p2) = (ans.clone(), p.clone());
            let _ = std::thread::Builder::new().name("coverswap".into()).spawn(move || {
                let kept = fvcaptions::Store::names_now(&p2);
                let r = fvengine::turn::swap_in(&p2, &tmp, ".fvcover.old").map_err(|e| fvlang::tf("cover.couldntSave", &[("name", &(files::name(&p2)).to_string()), ("e", &util::why(&e.to_string()))]));
                let _ = std::fs::remove_file(&tmp);
                if r.is_ok() {
                    super::editor::carry_captions(&p2, &kept);
                    crate::rotations::rebuild_thumbnails_now(&p2); // File Explorer, the strip and this window: the new cover
                }
                *a2.lock().unwrap() = Some(r.map(|_| p2));
            });
            cs.ans = ans;
            cs.stage = 1;
            self.cover = Some(cs);
            let _ = name;
            return;
        }
        self.replacing = None;
        self.reload_file(c, &p, true);
        if let (Some((t, playing)), Some(pl)) = (cs.at, self.vid.player.as_ref().filter(|_| self.vid.file.as_deref() == Some(p.as_path()))) {
            pl.seek(t);
            pl.set_playing(playing);
        }
        self.cover_done(c, &p, r.map(|_| ()));
    }

    fn cover_done(&mut self, c: &mut Ctx, p: &Path, r: Result<(), String>) {
        let msg = match &r {
            Ok(()) => fvlang::tf("cover.saved", &[("name", &(files::name(p)).to_string())]),
            Err(e) => e.clone(),
        };
        util::log(&format!("cover {}: {msg}", if r.is_ok() { "ok" } else { "failed" }));
        self.cover_last = Some(format!("{}: {}", if r.is_ok() { "ok" } else { "failed" }, msg));
        c.ui.toast(&msg, I_COVER);
    }

    /// Tests: how the last cover change ended; a cover save is running.
    pub fn t_cover(&self) -> (Option<String>, bool) {
        (self.cover_last.clone(), self.cover.is_some())
    }
    pub fn t_change_cover(&mut self, c: &mut Ctx) {
        self.change_cover(c);
    }
}
