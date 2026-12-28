// `--test cover` (phase 4c chat 2): Change cover (MP3) on COPIES (tests\cover.ps1: a tagged MP3, an untagged MP3,
// a WAV, and a see-through PNG of 1600 x 1200 as the picture, given by `--cover-from`, so no dialog). Hidden and
// silent. Checks: the song's video menu has "Change cover..."; on the tagged song (playing, at about 3 s) the save
// ends "Cover saved to X." and the song plays on from where it was; the file's tag holds the new JPEG; the untagged
// song gets one too; the WAV is told 1.x's "Changing the cover works for MP3 files for now." and stays untouched.
// tests\covercheck.py then checks the files byte by byte against the originals (sound unchanged, other frames kept,
// JPEG at most 1000 px, see-through parts on white).
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::sync::atomic::{AtomicU32, Ordering};

static BAD: AtomicU32 = AtomicU32::new(0);
static GONE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static AT: std::sync::Mutex<f64> = std::sync::Mutex::new(0.0);

fn chk(what: &str, ok: bool, detail: &str) {
    if !ok {
        BAD.fetch_add(1, Ordering::Relaxed);
    }
    util::log(&format!("test cover: {what}: {}{}", if ok { "ok" } else { "FAILED" }, if detail.is_empty() { String::new() } else { format!(" {detail}") }));
}

fn pos(v: &Viewer) -> (f64, bool) {
    v.t_player().map(|p| (p.position(), p.playing())).unwrap_or((-1.0, false))
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    match step {
        1 => {
            BAD.store(0, Ordering::Relaxed);
            if v.t_player().is_none() {
                return None;
            }
            v.t_player().unwrap().seek(3.0);
            v.t_player().unwrap().set_playing(true);
            Some(1.0)
        }
        2 => {
            let text = v.t_menu_text(c.ui, "video");
            chk("the song's menu has Change cover...", text.contains("Change cover..."), &format!("({text})"));
            *AT.lock().unwrap() = pos(v).0;
            v.t_change_cover(c);
            chk("the save starts", v.t_cover().1, &format!("toast {:?}", c.ui.t_toast_text()));
            Some(0.2)
        }
        3 => {
            if v.t_cover().1 {
                return None;
            }
            Some(1.5)
        }
        4 => {
            let (last, _) = v.t_cover();
            let p = v.t_cur_path();
            chk("it ends saved", last.as_deref().map(|l| l.starts_with("ok: Cover saved to ")).unwrap_or(false), &format!("{last:?}, toast {:?}", c.ui.t_toast_text()));
            let jpeg = crate::cover::read_cover(&p).unwrap_or_default();
            chk("the file's tag holds a JPEG", jpeg.starts_with(&[0xFF, 0xD8]), &format!("{} bytes", jpeg.len()));
            let (t, playing) = pos(v);
            let was = *AT.lock().unwrap();
            // where it was (+ the time the save took: it plays on), and playing
            chk("the song plays on from where it was", playing && t >= was - 0.3 && t < was + 6.0, &format!("{t:.2} s (was {was:.2}), playing {playing}"));
            chk("no copy left next to it", !std::path::PathBuf::from(format!("{}.fvcover.tmp", p.display())).exists() && !std::path::PathBuf::from(format!("{}.fvcover.old", p.display())).exists(), "");
            crate::vtest::shot(c, "cover_after");
            Some(1.0)
        }
        5 => {
            if !GONE.swap(true, Ordering::Relaxed) {
                v.t_go(c, 1); // the untagged MP3
                return None;
            }
            if v.t_player().is_none() {
                return None;
            }
            v.t_change_cover(c);
            Some(0.2)
        }
        6 => {
            if v.t_cover().1 {
                return None;
            }
            let (last, _) = v.t_cover();
            chk("the untagged song gets a cover", last.as_deref().map(|l| l.starts_with("ok: ")).unwrap_or(false), &format!("{last:?}"));
            let jpeg = crate::cover::read_cover(&v.t_cur_path()).unwrap_or_default();
            chk("its new tag holds the JPEG", jpeg.starts_with(&[0xFF, 0xD8]), "");
            v.t_go(c, 2); // the WAV
            Some(1.0)
        }
        7 => {
            if v.t_player().is_none() {
                return None;
            }
            let before = v.t_cover().0;
            v.t_change_cover(c);
            let toast = c.ui.t_toast_text().unwrap_or_default();
            chk("a WAV is told it's MP3 only", toast == "For now, only MP3 covers can be changed." && !v.t_cover().1 && v.t_cover().0 == before, &format!("({toast})"));
            Some(0.5)
        }
        _ => {
            util::log("test cover end");
            util::log(&format!("test cover: {}", if BAD.load(Ordering::Relaxed) == 0 { "all ok".to_string() } else { format!("{} FAILED", BAD.load(Ordering::Relaxed)) }));
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}
