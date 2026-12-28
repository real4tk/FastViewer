// `--test editor` (phase 4b, 4 Dec 2026): the editor end to end, hidden and silent, on SCRATCH copies only
// (tests\editor.ps1 makes the folder): a_clip.mp4 (a Medal-style clip, 3 sound tracks), b_photo.jpg,
// c_photo2.jpg, d_other.webp, e_nosound.mp4, f_turn.mp4. Saves go to `--save-to`, the "Recycle Bin" is
// `--test-bin`. Each save is checked with the engine's own probe (length, sound tracks, picture size).
//   trim bar + filmstrip + keys -> Save clip, Smaller file, compatible part, GIF, Send to Discord (10 MB)
//   -> switching files while a long job runs (the times) -> Cancel (nothing left behind)
//   -> Replace original (length, every track, the original in the bin, both dates)
//   -> crop a photo (copy and Save over it), a WebP (copy), a video (copy) -> Save a frame -> Convert to PNG
//   -> a video's turn saved into it.
// `--replace-fail convert|check|move` (with `--only-replace`): the replace must fail and leave the original
// byte-identical.
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::cell::RefCell;
use std::path::{Path, PathBuf};

#[derive(Default)]
struct St {
    ph: u32,
    t0: f64,
    bad: u32,
    dir: PathBuf,
    save: PathBuf,
    bin: PathBuf,
    orig: Option<(u64, u64, u64, usize, f64)>,
    switch_from: usize,
}

thread_local! {
    static S: RefCell<St> = RefCell::new(St::default());
}

fn log(s: &str) {
    util::log(&format!("test editor: {s}"));
}
fn chk(what: &str, ok: bool, d: &str) {
    if !ok {
        S.with(|s| s.borrow_mut().bad += 1);
    }
    log(&format!("{what}: {} {d}", if ok { "ok" } else { "FAILED" }));
}
fn ph() -> u32 {
    S.with(|s| s.borrow().ph)
}
fn next() {
    S.with(|s| {
        let mut s = s.borrow_mut();
        s.ph += 1;
        s.t0 = crate::anim::now();
    });
}
fn since() -> f64 {
    crate::anim::now() - S.with(|s| s.borrow().t0)
}
fn save_dir() -> PathBuf {
    S.with(|s| s.borrow().save.clone())
}
fn dir() -> PathBuf {
    S.with(|s| s.borrow().dir.clone())
}
fn stamps(p: &Path) -> (u64, u64) {
    use std::os::windows::fs::MetadataExt;
    std::fs::metadata(p).map(|m| (m.creation_time(), m.last_write_time())).unwrap_or((0, 0))
}
fn probe(p: &Path) -> Option<fvengine::probe::Info> {
    fvengine::probe::probe(p, false).ok()
}
fn md5ish(p: &Path) -> u64 {
    // a cheap whole-file hash (FNV-1a over the bytes)
    let Ok(b) = std::fs::read(p) else { return 0 };
    let mut h: u64 = 0xcbf29ce484222325;
    for x in b {
        h ^= x as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// A job is running: wait (true); done: false.
fn busy(v: &Viewer) -> bool {
    v.t_job().0 || v.t_turning()
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    use windows::Win32::UI::Input::KeyboardAndMouse::*;
    if step == 1 {
        let cur = v.t_cur_path();
        let d = cur.parent().map(Path::to_path_buf).unwrap_or_default();
        let save = util::arg("--save-to").map(PathBuf::from).unwrap_or_else(|| d.join("saved"));
        let bin = util::arg("--test-bin").map(PathBuf::from).unwrap_or_else(|| d.join("bin"));
        let _ = std::fs::create_dir_all(&save);
        S.with(|s| {
            let mut s = s.borrow_mut();
            s.dir = d;
            s.save = save;
            s.bin = bin;
            s.t0 = crate::anim::now();
            s.ph = if util::flag("--only-replace") { 40 } else { 0 };
        });
        return Some(1.0);
    }
    let only_replace = util::flag("--only-replace");
    thread_local! { static LAST: std::cell::Cell<u32> = const { std::cell::Cell::new(u32::MAX) }; }
    if LAST.with(|l| l.replace(ph())) != ph() {
        log(&format!("phase {}", ph()));
        // on the real screen (`--show`, tests\visible-editor.sh): what the window looks like as each phase starts
        if util::flag("--show") {
            let h = windows::Win32::Foundation::HWND(v.t_hwnd() as _);
            let r = crate::vtest_behind::client(h);
            crate::vtest_behind::save_rect(r.left, r.top, r.right - r.left, r.bottom - r.top, &format!("ed_phase_{:02}", ph()));
        }
    }
    match ph() {
        // ---------------------------------------------------------------- the trim bar
        0 => {
            if v.t_video_ready().is_none() {
                return if since() > 15.0 { end(c, "the video never got ready") } else { Some(0.2) };
            }
            v.t_do(c, "trim");
            chk("Ctrl+T opens the trim bar", v.t_trim().is_some(), "");
            next();
            Some(0.3)
        }
        1 => {
            let tiles = v.t_trim().map(|t| t.5).unwrap_or(0);
            if tiles < 6 && since() < 8.0 {
                return Some(0.2);
            }
            let (made, ms) = crate::strip::stats();
            chk("the filmstrip fills", tiles >= 6, &format!("({tiles} pictures in {:.2} s; {made} made, {:.1} ms each)", since(), if made > 0 { ms / made as f64 } else { 0.0 }));
            // next file is off while trimming; Right moves the chosen handle (the start) one picture
            let name = v.t_cur_name();
            let a0 = v.t_trim().map(|t| t.0).unwrap_or(-1.0);
            v.t_key(c, VK_RIGHT.0, false, false);
            let a1 = v.t_trim().map(|t| t.0).unwrap_or(-1.0);
            chk("Right moves the start a picture, not the file", v.t_cur_name() == name && a1 > a0 && a1 - a0 < 0.05, &format!("({a0:.3} -> {a1:.3})"));
            v.t_key(c, VK_NEXT.0, false, false);
            chk("Page Down doesn't change the file while trimming", v.t_cur_name() == name, "");
            let before = v.t_cur_name();
            v.t_wheel_here(c, -1.0);
            chk("the wheel doesn't change the file while trimming", v.t_cur_name() == before, "");
            v.t_trim_set(c, 2.0, 6.0);
            v.t_trim_menu(c, 1); // Save clip
            chk("Save clip starts a job", v.t_job().0, "");
            next();
            Some(0.3)
        }
        2 => {
            if busy(v) {
                return Some(0.25);
            }
            let out = save_dir().join("a_clip (clip).mp4");
            let i = probe(&out);
            let src = probe(&dir().join("a_clip.mp4"));
            let (secs, tracks) = i.as_ref().map(|i| (i.seconds, i.sound.tracks)).unwrap_or((0.0, 0));
            let st = src.as_ref().map(|i| i.sound.tracks).unwrap_or(0);
            chk("Save clip: 4 s kept", (secs - 4.0).abs() < 0.12, &format!("({secs:.3} s; {:?})", v.t_job().1));
            chk("Save clip: every sound track (as the Sound setting: mixed when several)", tracks >= 1 && st >= 1, &format!("({tracks} of {st})"));
            chk("Save clip ends trimming (1.x)", v.t_trim().is_none(), "");
            v.t_do(c, "trim");
            v.t_trim_set(c, 2.0, 6.0);
            v.t_trim_menu(c, 2); // Smaller file
            next();
            Some(0.3)
        }
        3 => {
            if busy(v) {
                return Some(0.25);
            }
            let a = std::fs::metadata(save_dir().join("a_clip (clip).mp4")).map(|m| m.len()).unwrap_or(0);
            let b = std::fs::metadata(save_dir().join("a_clip (smaller).mp4")).map(|m| m.len()).unwrap_or(0);
            chk("Smaller file is smaller", b > 0 && b < a, &format!("({} vs {} bytes; {:?})", b, a, v.t_job().1));
            v.t_do(c, "trim");
            v.t_trim_set(c, 2.0, 6.0);
            v.t_trim_menu(c, 3); // compatible part
            next();
            Some(0.3)
        }
        4 => {
            if busy(v) {
                return Some(0.25);
            }
            let i = probe(&save_dir().join("a_clip (compatible).mp4"));
            let ok = i.as_ref().map(|i| i.compatible && (i.seconds - 4.0).abs() < 0.15 && i.sound.tracks == 1).unwrap_or(false);
            chk("compatible part: H.264 + AAC, 4 s, one track", ok, &format!("({:?})", i.as_ref().map(|i| (i.seconds, i.sound.tracks, i.video.as_ref().map(|v| v.codec.clone())))));
            v.t_do(c, "trim");
            v.t_trim_set(c, 2.0, 4.0);
            v.t_trim_menu(c, 10 + 320); // GIF 320
            next();
            Some(0.3)
        }
        5 => {
            if busy(v) {
                return Some(0.25);
            }
            let g = save_dir().join("a_clip.gif");
            let head = std::fs::read(&g).map(|b| b.get(0..6).map(|x| x.to_vec()).unwrap_or_default()).unwrap_or_default();
            chk("GIF made", head == b"GIF89a", &format!("({} bytes; {:?})", std::fs::metadata(&g).map(|m| m.len()).unwrap_or(0), v.t_job().1));
            v.t_do(c, "trim");
            v.t_trim_set(c, 0.0, 20.0);
            v.t_trim_menu(c, 20 + 20); // Discord 20 MB (10 MB is gone: round 5)
            next();
            Some(0.3)
        }
        6 => {
            if busy(v) {
                return Some(0.25);
            }
            let line = v.t_job().1.unwrap_or_default();
            let f = std::fs::read_dir(save_dir()).ok().and_then(|r| r.flatten().map(|e| e.path()).find(|p| p.file_name().map(|n| n.to_string_lossy().contains("(20 MB)")).unwrap_or(false)));
            let size = f.as_ref().and_then(|p| std::fs::metadata(p).ok()).map(|m| m.len()).unwrap_or(u64::MAX);
            chk("Send to Discord fits in 20 MB", size <= 19_800_000, &format!("({size} bytes; {line})"));
            // a long job, and the files switched while it runs
            v.t_do(c, "trim");
            v.t_trim_set(c, 0.0, 1e9);
            v.t_trim_menu(c, 2); // Smaller file of the whole clip: several seconds of encoding
            v.switch_ms.clear();
            S.with(|s| s.borrow_mut().switch_from = 0);
            next();
            Some(0.4)
        }
        7 => {
            // switch through the folder and back while it runs
            let n = S.with(|s| s.borrow().switch_from);
            if n < 10 && v.t_job().0 {
                v.t_step(c, if n < 5 { 1 } else { -1 });
                S.with(|s| s.borrow_mut().switch_from += 1);
                return Some(0.35);
            }
            let ms = v.switch_ms.clone();
            let worst = ms.iter().cloned().fold(0.0, f64::max);
            chk("switching while a job runs stays instant", !ms.is_empty() && worst < 120.0, &format!("({} switches, worst {worst:.0} ms, all {:?})", ms.len(), ms.iter().map(|x| x.round() as i64).collect::<Vec<_>>()));
            chk("the job was still running while switching", v.t_job().0, "");
            v.t_job_cancel();
            next();
            Some(0.3)
        }
        8 => {
            if busy(v) {
                return if since() > 10.0 { end(c, "Cancel didn't stop the job") } else { Some(0.2) };
            }
            let left: Vec<String> = std::fs::read_dir(save_dir()).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".fvpart") || n.contains("(smaller 2)")).collect()).unwrap_or_default();
            chk("Cancel leaves nothing half-made", left.is_empty(), &format!("({left:?}; {:?})", v.t_job().1));
            if let Some(i) = v.t_index_of("a_clip.mp4") {
                v.t_go(c, i);
            }
            next();
            Some(1.0)
        }
        // ---------------------------------------------------------------- trim zoom (1.32.0)
        9 => {
            if v.t_video_ready().is_none() {
                return Some(0.2);
            }
            v.t_do(c, "trim");
            v.t_trim_set(c, 2.0, 12.0);
            if c.ui.layout_dirty {
                c.ui.layout();
            }
            let Some((_, y, finest, fl, hx)) = v.t_trim_geo(c.ui, 12.0) else { return end(c, "no trim bar for the zoom") };
            let took = v.t_trim_press(c, hx, y);
            chk("a press on the end handle takes it", took, &format!("(x {hx:.1}; finest {finest:.3} s, a picture {fl:.4} s)"));
            S.with(|s| s.borrow_mut().switch_from = hx.to_bits() as usize);
            next();
            // (held still 0.4 s, round 3, then the glide)
            Some(0.75)
        }
        10 => {
            // held still 0.4 s: zoomed in once (to single frames), the handle still under the pointer
            let t = v.t_trim().unwrap_or_default();
            let hx = f32::from_bits(S.with(|s| s.borrow().switch_from) as u32);
            let geo = v.t_trim_geo(c.ui, t.1);
            let under = geo.map(|g| (g.4 - hx).abs()).unwrap_or(99.0);
            chk("held still: zoomed in once", t.4 == 1 && t.3 < 20.0 * 0.5, &format!("(level {}, {:.3} s shown)", t.4, t.3));
            chk("the handle stays under the pointer", under < 3.0, &format!("({under:.1} px off)"));
            next();
            Some(2.2)
        }
        11 => {
            // still longer: NO further zoom (the user, 5 Dec 2026: one level only), the end on the picture grid
            let t = v.t_trim().unwrap_or_default();
            let g = v.t_trim_geo(c.ui, t.1).unwrap_or_default();
            let (finest, fl) = (g.2, g.3);
            let k = (t.1 / fl).round();
            let on_grid = (t.1 - (k * fl + fl * 0.3)).abs() < 1e-6;
            chk("held still longer: no further zoom (one level)", t.4 == 1 && (t.3 - finest).abs() <= finest * 0.02, &format!("(level {}, {:.4} s shown, the one level {finest:.4})", t.4, t.3));
            chk("zoomed in, the end sits on a picture", on_grid, &format!("(end {:.5}, picture {k})", t.1));
            // a fast move: back to the whole video
            let hx = f32::from_bits(S.with(|s| s.borrow().switch_from) as u32);
            for i in 1..=6 {
                v.t_trim_drag(c, hx + i as f32 * 15.0);
            }
            next();
            Some(0.45)
        }
        12 => {
            let t = v.t_trim().unwrap_or_default();
            let g = v.t_trim_geo(c.ui, t.1).unwrap_or_default();
            chk("a fast move zooms out (to the whole video)", t.3 > g.2 * 2.0 && t.4 == 0, &format!("(level {}, {:.4} s shown)", t.4, t.3));
            v.t_trim_release(c);
            next();
            Some(0.4)
        }
        13 => {
            let t = v.t_trim().unwrap_or_default();
            chk("let go: the whole video again", (t.3 - 20.0).abs() < 0.2 && t.4 == 0, &format!("({:.3} s shown, level {})", t.3, t.4));
            chk("the handles never crossed", t.0 < t.1, &format!("({:.3} .. {:.3})", t.0, t.1));
            // the Sound panel: a row per source of the Medal clip (game, mic; the ready mix is not a source)
            v.t_trim_click(c, "sound");
            let rows = v.t_trim_sound_rows();
            chk("Sound opens a row per source", rows.map(|n| n >= 2).unwrap_or(false), &format!("({rows:?})"));
            v.t_trim_sound_set(c, 1, 0); // the mic off
            chk("a source's volume is kept (soundVol=)", v.t_sound_vol().get(1) == Some(&0), &format!("({:?})", v.t_sound_vol()));
            v.t_trim_set(c, 2.0, 6.0);
            v.t_trim_menu(c, 1);
            next();
            Some(0.3)
        }
        14 => {
            if busy(v) {
                return Some(0.25);
            }
            let line = v.t_job().1.unwrap_or_default();
            let out = save_dir().join("a_clip (clip 2).mp4");
            let i = probe(&out);
            chk("Save clip with the mic off: one track, 4 s", i.as_ref().map(|i| i.sound.tracks == 1 && (i.seconds - 4.0).abs() < 0.12).unwrap_or(false), &format!("({line})"));
            // (the mic at 0 %: only the game track is left, at 100 %, so it is copied as it is; Auto mixes 2 tracks)
            // (the user's own settings may keep the game track louder, e.g. soundVol=200: then it is mixed alone at
            // that volume, "1 track(s) mixed into one", 6 Dec 2026 visible run)
            let game = v.t_sound_vol().first().copied().unwrap_or(100);
            let want = if game == 100 { line.contains("sound: copied") } else { line.contains("sound: 1 track") };
            chk("the volumes reach the engine (the mic left out)", want && !line.contains("2 track"), &format!("(game {game} %)"));
            v.t_trim_sound_set(c, 1, 100);
            // Keep speed: 2x, a 4 s part becomes 2 s
            v.t_speed(c, 2.0);
            v.t_do(c, "trim");
            v.t_trim_set(c, 2.0, 6.0);
            v.t_trim_menu(c, 1);
            next();
            Some(0.3)
        }
        15 => {
            if busy(v) {
                return Some(0.25);
            }
            let line = v.t_job().1.unwrap_or_default();
            let out = save_dir().join("a_clip (clip 3).mp4");
            let i = probe(&out);
            chk("Keep speed at 2x: the 4 s part is 2 s long", i.as_ref().map(|i| (i.seconds - 2.0).abs() < 0.12).unwrap_or(false), &format!("({:?} s; {line})", i.as_ref().map(|i| i.seconds)));
            v.t_speed(c, 1.0);
            v.t_do(c, "trim");
            next();
            Some(0.4)
        }
        16 => {
            // frame-exact (1.32.0, 1.x's trimzoom test): handles snapped at the finest step round pictures 99 and 118
            // (start k*fl - 0.3fl, end k*fl + 0.3fl) -> the saved clip is pictures 99..118: exactly 20
            let fl = probe(&v.t_cur_path()).and_then(|i| i.video.map(|f| 1.0 / f.fps)).unwrap_or(1.0 / 60.0);
            v.t_trim_set(c, 99.0 * fl - 0.3 * fl, 118.0 * fl + 0.3 * fl);
            v.t_trim_menu(c, 1);
            S.with(|s| s.borrow_mut().switch_from = fl.to_bits() as _);
            next();
            Some(0.3)
        }
        17 => {
            if busy(v) {
                return Some(0.25);
            }
            let fl = f64::from_bits(S.with(|s| s.borrow().switch_from) as u64);
            let line = v.t_job().1.unwrap_or_default();
            let i = probe(&save_dir().join("a_clip (clip 4).mp4"));
            let n = i.as_ref().map(|i| i.seconds / fl).unwrap_or(0.0);
            chk("frame-exact: pictures 99..118 saved = 20 pictures", (n - 20.0).abs() < 0.5, &format!("({n:.2} pictures; {line})"));
            S.with(|s| s.borrow_mut().ph = 40);
            Some(0.3)
        }
        // ---------------------------------------------------------------- Replace original
        40 => {
            // on a_clip.mp4 (back on it)
            if !v.t_cur_name().starts_with("a_clip") {
                let i = v.t_index_of("a_clip.mp4");
                if let Some(i) = i {
                    v.t_go(c, i);
                }
                return Some(0.8);
            }
            if v.t_video_ready().is_none() {
                return Some(0.2);
            }
            let p = dir().join("a_clip.mp4");
            let i = probe(&p);
            let (cr, md) = stamps(&p);
            S.with(|s| s.borrow_mut().orig = Some((cr, md, md5ish(&p), i.as_ref().map(|i| i.sound.tracks).unwrap_or(0), i.as_ref().map(|i| i.seconds).unwrap_or(0.0))));
            v.t_do(c, "trim");
            v.t_trim_set(c, 1.0, 5.0);
            v.t_trim_replace_confirm(c);
            next();
            Some(0.3)
        }
        41 => {
            if busy(v) {
                return Some(0.25);
            }
            let p = dir().join("a_clip.mp4");
            let (cr0, md0, h0, tr0, _s0) = S.with(|s| s.borrow().orig).unwrap_or_default();
            let fail = util::arg("--replace-fail");
            if let Some(stage) = fail {
                chk(&format!("forced failure at {stage}: the original is byte-identical"), md5ish(&p) == h0 && h0 != 0, "");
                chk(&format!("forced failure at {stage}: its dates are as they were"), stamps(&p) == (cr0, md0), "");
                let left: Vec<String> = std::fs::read_dir(dir()).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".fv")).collect()).unwrap_or_default();
                chk(&format!("forced failure at {stage}: nothing left behind"), left.is_empty(), &format!("({left:?})"));
                chk(&format!("forced failure at {stage}: a plain message"), v.t_job().1.map(|l| l.starts_with("failed")).unwrap_or(false) || v.t_card_text(c).contains("Couldn't"), &format!("({:?} / {})", v.t_job().1, v.t_card_text(c)));
                return end(c, "");
            }
            let i = probe(&p);
            let (secs, tracks) = i.as_ref().map(|i| (i.seconds, i.sound.tracks)).unwrap_or((0.0, 0));
            chk("Replace: the file is the 4 s clip", (secs - 4.0).abs() < 0.12, &format!("({secs:.3} s; {:?})", v.t_job().1));
            chk("Replace: every sound track kept", tracks == tr0 && tr0 > 0, &format!("({tracks} of {tr0})"));
            let (cr, md) = stamps(&p);
            chk("Replace: both dates kept", cr == cr0 && md == md0, &format!("({cr}/{md} vs {cr0}/{md0})"));
            let binned = S.with(|s| s.borrow().bin.join("a_clip.mp4"));
            chk("Replace: the original is in the Recycle Bin, whole", md5ish(&binned) == h0, "");
            let left: Vec<String> = std::fs::read_dir(dir()).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".fv")).collect()).unwrap_or_default();
            chk("Replace: nothing left behind", left.is_empty(), &format!("({left:?})"));
            chk("Replace: the clip plays on screen", v.t_cur_name() == "a_clip.mp4", &v.t_cur_name());
            if only_replace {
                return end(c, "");
            }
            next();
            Some(1.0)
        }
        // ---------------------------------------------------------------- crop
        42 => {
            if v.t_video_ready().map(|d| (d - 4.0).abs() < 0.3).unwrap_or(false) || since() > 4.0 {
                let d = v.t_video_ready();
                chk("after Replace the player shows the clip's length", d.map(|d| (d - 4.0).abs() < 0.3).unwrap_or(false), &format!("({d:?})"));
                if let Some(i) = v.t_index_of("b_photo.jpg") {
                    v.t_go(c, i);
                }
                next();
                return Some(1.0);
            }
            Some(0.2)
        }
        43 => {
            v.t_do(c, "crop");
            let k = v.t_crop();
            chk("C opens crop on a photo", k.is_some(), &format!("({:?})", k.map(|k| (k.1, k.2))));
            v.t_crop_set(c, [0.1, 0.2, 0.5, 0.4], 0);
            v.t_crop_save(c, false);
            next();
            Some(0.3)
        }
        44 => {
            if busy(v) {
                return Some(0.25);
            }
            let src = probe_photo(&dir().join("b_photo.jpg"));
            let out = probe_photo(&save_dir().join("b_photo (cropped).jpg"));
            let ok = match (src, out) {
                (Some((w, h)), Some((ow, oh))) => (ow as f64 - w as f64 * 0.5).abs() <= 2.0 && (oh as f64 - h as f64 * 0.4).abs() <= 2.0,
                _ => false,
            };
            chk("crop a copy of a photo: the right size", ok, &format!("({src:?} -> {out:?}; {:?})", v.t_job().1));
            if let Some(i) = v.t_index_of("c_photo2.jpg") {
                v.t_go(c, i);
            }
            next();
            Some(1.0)
        }
        45 => {
            let p = dir().join("c_photo2.jpg");
            let (cr0, _) = stamps(&p);
            S.with(|s| s.borrow_mut().orig = Some((cr0, 0, md5ish(&p), 0, 0.0)));
            v.t_do(c, "crop");
            v.t_crop_set(c, [0.0, 0.0, 0.5, 0.5], 2); // square
            v.t_crop_save(c, true);
            next();
            Some(0.3)
        }
        46 => {
            if busy(v) {
                return Some(0.25);
            }
            let p = dir().join("c_photo2.jpg");
            let (cr0, _, h0, _, _) = S.with(|s| s.borrow().orig).unwrap_or_default();
            let out = probe_photo(&p);
            chk("crop Save: the file is square now", out.map(|(w, h)| (w as i64 - h as i64).abs() <= 1).unwrap_or(false), &format!("({out:?}; {:?})", v.t_job().1));
            chk("crop Save: creation time kept", stamps(&p).0 == cr0, "");
            let binned = S.with(|s| s.borrow().bin.join("c_photo2.jpg"));
            chk("crop Save: the original is in the Recycle Bin", md5ish(&binned) == h0, "");
            if let Some(i) = v.t_index_of("d_other.webp") {
                v.t_go(c, i);
            }
            next();
            Some(1.0)
        }
        47 => {
            v.t_do(c, "crop");
            v.t_crop_set(c, [0.25, 0.25, 0.5, 0.5], 0);
            v.t_crop_save(c, false);
            next();
            Some(0.3)
        }
        48 => {
            if busy(v) {
                return Some(0.25);
            }
            let out = save_dir().join("d_other (cropped).png");
            chk("crop a WebP: a PNG copy", probe_photo(&out).is_some(), &format!("({:?})", v.t_job().1));
            if let Some(i) = v.t_index_of("e_nosound.mp4") {
                v.t_go(c, i);
            }
            next();
            Some(1.5)
        }
        49 => {
            if v.t_video_ready().is_none() {
                return Some(0.2);
            }
            v.t_do(c, "crop");
            v.t_crop_set(c, [0.0, 0.0, 0.5, 1.0], 0);
            v.t_crop_save(c, false);
            next();
            Some(0.3)
        }
        50 => {
            if busy(v) {
                return Some(0.25);
            }
            let src = probe(&dir().join("e_nosound.mp4"));
            let out = probe(&save_dir().join("e_nosound (cropped).mp4"));
            let sw = src.as_ref().and_then(|i| i.video.as_ref()).map(|v| (v.width, v.height));
            let ow = out.as_ref().and_then(|i| i.video.as_ref()).map(|v| (v.width, v.height));
            let ok = match (sw, ow) {
                (Some((w, h)), Some((a, b))) => (a as i64 - w as i64 / 2).abs() <= 2 && (b as i64 - h as i64).abs() <= 2,
                _ => false,
            };
            chk("crop a video: half its width", ok, &format!("({sw:?} -> {ow:?}; {:?})", v.t_job().1));
            // Save a frame (PNG, as shown)
            v.t_do(c, "saveFrame");
            next();
            Some(0.6)
        }
        51 => {
            let png = std::fs::read_dir(save_dir()).ok().and_then(|r| r.flatten().map(|e| e.path()).find(|p| p.extension().map(|e| e == "png").unwrap_or(false) && p.file_name().map(|n| n.to_string_lossy().starts_with("e_nosound ")).unwrap_or(false)));
            chk("Save a frame: a PNG", png.as_ref().and_then(|p| probe_photo(p)).is_some(), &format!("({png:?})"));
            if let Some(i) = v.t_index_of("b_photo.jpg") {
                v.t_go(c, i);
            }
            next();
            Some(1.0)
        }
        52 => {
            v.t_do(c, "toPng");
            next();
            Some(0.3)
        }
        53 => {
            if busy(v) {
                return Some(0.25);
            }
            let src = probe_photo(&dir().join("b_photo.jpg"));
            let out = probe_photo(&save_dir().join("b_photo.png"));
            chk("Convert to PNG: same size", src.is_some() && src == out, &format!("({src:?} / {out:?}; {:?})", v.t_job().1));
            if let Some(i) = v.t_index_of("f_turn.mp4") {
                v.t_go(c, i);
            }
            next();
            Some(1.5)
        }
        54 => {
            if v.t_video_ready().is_none() {
                return Some(0.2);
            }
            v.t_do(c, "rotate");
            v.t_do(c, "saveRotation");
            next();
            Some(0.3)
        }
        55 => {
            if busy(v) {
                return if since() > 20.0 { end(c, "the turn was never saved") } else { Some(0.25) };
            }
            let p = dir().join("f_turn.mp4");
            let t = fvengine::turn::read_turn(&p);
            chk("a video's turn saved into it", t == Some(90), &format!("({t:?})"));
            chk("the window has no turn left on it", v.t_rotation().rem_euclid(360) == 0, &format!("({})", v.t_rotation()));
            let left: Vec<String> = std::fs::read_dir(dir()).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".fv")).collect()).unwrap_or_default();
            chk("nothing left behind in the folder", left.is_empty(), &format!("({left:?})"));
            end(c, "")
        }
        _ => end(c, ""),
    }
}

/// A picture's size as Windows reads it (upright as stored; the tests use photos without a turn tag).
fn probe_photo(p: &Path) -> Option<(u32, u32)> {
    use windows::Win32::Foundation::GENERIC_READ;
    use windows::Win32::Graphics::Imaging::*;
    use windows::Win32::System::Com::*;
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let d = wic.CreateDecoderFromFilename(&windows::core::HSTRING::from(p.as_os_str()), None, GENERIC_READ, WICDecodeMetadataCacheOnDemand).ok()?;
        let f = d.GetFrame(0).ok()?;
        let (mut w, mut h) = (0, 0);
        f.GetSize(&mut w, &mut h).ok()?;
        Some((w, h))
    }
}

fn end(c: &mut Ctx, why: &str) -> Option<f64> {
    if !why.is_empty() {
        chk(why, false, "");
    }
    let n = S.with(|s| s.borrow().bad);
    log(&format!("{}", if n == 0 { "ok".to_string() } else { format!("{n} FAILED") }));
    util::log("test editor end");
    c.acts.push(Act::Close);
    Some(30.0)
}
