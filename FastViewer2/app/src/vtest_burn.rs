// `--test burn` (phase 4c chat 2): "Save a copy with captions" on a COPY (tests\burn.ps1 copies tests\subs\a_clip.mp4
// + a_clip.srt and c_clip.mp4 into a scratch folder; the copy goes to `--save-to`). Hidden and silent. Checks here:
// the action is in the menu for a video with subtitles, it starts one job, the copy keeps the length, the picture
// size and the sound; a video without subtitles gets "This video has no captions or subtitles yet." and no job. The
// pictures themselves (text where a line is, nothing changed where none is) are checked afterwards by
// tests\burncheck.py with ffmpeg (tests only). Control: `--no-burn` saves without the text, so burncheck.py FAILS.
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::sync::atomic::{AtomicU32, Ordering};

static BAD: AtomicU32 = AtomicU32::new(0);

fn chk(what: &str, ok: bool, detail: &str) {
    if !ok {
        BAD.fetch_add(1, Ordering::Relaxed);
    }
    util::log(&format!("test burn: {what}: {}{}", if ok { "ok" } else { "FAILED" }, if detail.is_empty() { String::new() } else { format!(" {detail}") }));
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let save_to = std::path::PathBuf::from(util::arg("--save-to").unwrap_or_default());
    let dir = v.t_cur_path().parent().map(|d| d.to_path_buf()).unwrap_or_default();
    // (None: the same step again a moment later)
    match step {
        1 => {
            BAD.store(0, Ordering::Relaxed);
            if v.t_player().is_none() || v.t_subs_count() == 0 {
                return None;
            }
            Some(0.5)
        }
        2 => {
            let menu = v.t_subs_menu_labels();
            chk("in the CC menu", menu.iter().any(|l| l == "Save a copy with subtitles..."), &format!("{menu:?}"));
            v.t_do(c, "burnCaptions");
            chk("starts a job", v.t_job().0, "");
            Some(0.5)
        }
        3 => {
            if v.t_job().0 {
                return None;
            }
            let out = save_to.join("a_clip (captions).mp4");
            let i = fvengine::probe::probe(&out, false).ok();
            let s = fvengine::probe::probe(&dir.join("a_clip.mp4"), false).ok();
            util::log(&format!("test burn: job said {:?}", v.t_job().1));
            chk("a copy", i.is_some(), &out.display().to_string());
            if let (Some(i), Some(s)) = (i, s) {
                chk("same length", (i.seconds - s.seconds).abs() < 0.1, &format!("({:.3} / {:.3} s)", i.seconds, s.seconds));
                let (iv, sv) = (i.video.as_ref().map(|f| (f.width, f.height, (f.fps * 100.0).round())), s.video.as_ref().map(|f| (f.width, f.height, (f.fps * 100.0).round())));
                chk("same picture size and rate", iv.is_some() && iv == sv, &format!("({iv:?} / {sv:?})"));
                chk("the sound kept", i.sound.tracks >= 1 && i.sound.tracks == s.sound.tracks.min(i.sound.tracks.max(1)), &format!("({} / {})", i.sound.tracks, s.sound.tracks));
            }
            util::log(&format!("test burn: copy {}", out.display()));
            v.t_do(c, "trim");
            Some(1.0)
        }
        // Send to Discord with "Burn in captions" (1.x discordBurn)
        4 => {
            let labels = v.t_discord_labels();
            chk("Send to Discord offers Burn in captions, off at first", labels.first().map(|s| s.as_str()) == Some("Burn in subtitles") && !v.t_discord_burn(), &format!("{labels:?}"));
            v.t_trim_menu(c, 7);
            chk("Burn in captions turns on", v.t_discord_burn(), "");
            v.t_trim_set(c, 0.0, 20.0);
            v.t_trim_menu(c, 20 + 20); // 20 MB
            chk("Send to Discord starts a job", v.t_job().0, "");
            Some(0.5)
        }
        5 => {
            if v.t_job().0 {
                return None;
            }
            let out = save_to.join("a_clip (20 MB).mp4");
            util::log(&format!("test burn: discord job said {:?}", v.t_job().1));
            chk("a Discord copy", out.exists(), &out.display().to_string());
            util::log(&format!("test burn: discord {}", out.display()));
            v.t_go(c, 1); // c_clip.mp4: no subtitles
            Some(1.5)
        }
        6 => {
            chk("the next video has none", v.t_cur_path().ends_with("c_clip.mp4") && v.t_subs_count() == 0, &v.t_cur_path().display().to_string());
            v.t_do(c, "burnCaptions");
            chk("no subtitles: no job", !v.t_job().0, "");
            let toast = c.ui.t_toast_text().unwrap_or_default();
            chk("no subtitles: says so", toast.contains("This video has no subtitles yet."), &format!("({toast:?})"));
            let n = BAD.load(Ordering::Relaxed);
            util::log(&if n == 0 { "test burn: all ok".to_string() } else { format!("test burn: {n} FAILED") });
            util::log("test burn end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
        _ => None,
    }
}
