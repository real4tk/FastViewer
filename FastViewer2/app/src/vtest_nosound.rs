// `--test nosound` (phase 4b chat 3, 6 Dec 2026), run by tests\nosound.ps1 on SCRATCH copies (saves to `--save-to`,
// the "Recycle Bin" is `--test-bin`):
//   "an option to remove the sound from a video for good. As a save choice in the editor (a copy without sound, next
//    to the file) and together with Replace original (the same file, without sound, keeping its name, dates and the
//    original in the Recycle Bin like Replace does). The picture must be copied, not re-encoded, so it's instant and
//    loses no quality."
//   a_clip.mp4 (H.264, 3 sound tracks): the menu has both rows -> Save without sound (whole: no track, same length,
//     picture copied, instant, original untouched) -> the same on a selected part (4 s, no track) -> Replace original
//     without sound (asks first; no track, same length, both dates, the original whole in the bin, nothing left)
//   b_hevc.mp4 (HEVC with sound): Save without sound copies the picture too
//   c_nosound.mp4: nothing to remove, so the menu has neither row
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
    secs0: f64,
    orig: (u64, u64, u64),
}
thread_local! {
    static S: RefCell<St> = RefCell::new(St::default());
}
fn log(s: &str) {
    util::log(&format!("test nosound: {s}"));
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
fn dir() -> PathBuf {
    S.with(|s| s.borrow().dir.clone())
}
fn save_dir() -> PathBuf {
    S.with(|s| s.borrow().save.clone())
}
fn stamps(p: &Path) -> (u64, u64) {
    use std::os::windows::fs::MetadataExt;
    std::fs::metadata(p).map(|m| (m.creation_time(), m.last_write_time())).unwrap_or((0, 0))
}
fn probe(p: &Path) -> Option<fvengine::probe::Info> {
    fvengine::probe::probe(p, false).ok()
}
fn hash(p: &Path) -> u64 {
    let Ok(b) = std::fs::read(p) else { return 0 };
    let mut h: u64 = 0xcbf29ce484222325;
    for x in b {
        h ^= x as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}
fn busy(v: &Viewer) -> bool {
    v.t_job().0
}
/// "done 0.27 s: ..." -> 0.27
fn took(line: &str) -> f64 {
    line.strip_prefix("done ").and_then(|r| r.split(' ').next()).and_then(|x| x.parse().ok()).unwrap_or(99.0)
}
/// On `name` with its video ready and the trim bar open (None: not yet).
fn on(v: &mut Viewer, c: &mut Ctx, name: &str) -> Option<f64> {
    if v.t_cur_name() != name {
        if v.t_trim().is_some() {
            v.t_do(c, "trim");
        }
        if let Some(i) = v.t_index_of(name) {
            v.t_go(c, i);
        }
        return None;
    }
    let d = v.t_video_ready()?;
    if v.t_trim().is_none() {
        v.t_do(c, "trim");
        return None;
    }
    Some(d)
}
fn copy_checks(what: &str, out: &Path, secs: f64, line: &str) {
    let i = probe(out);
    let (s, tr) = i.as_ref().map(|i| (i.seconds, i.sound.tracks)).unwrap_or((0.0, 99));
    log(&format!("{what}: {line}"));
    chk(&format!("{what}: saved next to it"), out.exists(), &format!("({})", out.display()));
    chk(&format!("{what}: no sound track"), tr == 0, &format!("({tr})"));
    chk(&format!("{what}: the length"), (s - secs).abs() < 0.12, &format!("({s:.3} s of {secs:.3})"));
    chk(&format!("{what}: the picture copied as it is"), line.contains("picture: copied") && !line.contains("encoded as"), "");
    chk(&format!("{what}: instant"), took(line) < 1.5, &format!("({:.2} s)", took(line)));
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    if step == 1 {
        let d = v.t_cur_path().parent().map(Path::to_path_buf).unwrap_or_default();
        let save = util::arg("--save-to").map(PathBuf::from).unwrap_or_else(|| d.join("saved"));
        let bin = util::arg("--test-bin").map(PathBuf::from).unwrap_or_else(|| d.join("bin"));
        let _ = std::fs::create_dir_all(&save);
        S.with(|s| {
            let mut s = s.borrow_mut();
            s.dir = d;
            s.save = save;
            s.bin = bin;
            s.t0 = crate::anim::now();
        });
        log("start");
        return Some(1.0);
    }
    if since() > 120.0 {
        return end(c, &format!("stuck in phase {}", ph()));
    }
    match ph() {
        // ------------------------------------------------ a_clip: the menu, then Save without sound (whole)
        0 => {
            let Some(d) = on(v, c, "a_clip.mp4") else { return Some(0.3) };
            if since() < 1.5 {
                return Some(0.3); // (the background probe: the menu knows the tracks)
            }
            let labels = v.t_trim_more_labels(c);
            log(&format!("menu: {labels:?}"));
            chk("the save menu has Save without sound", labels.iter().any(|l| l == "Save without sound"), "");
            chk("... and Replace original without sound", labels.iter().any(|l| l == "Replace original without sound"), "");
            let p = dir().join("a_clip.mp4");
            S.with(|s| {
                let mut s = s.borrow_mut();
                s.secs0 = d;
                s.orig = (stamps(&p).0, stamps(&p).1, hash(&p));
            });
            v.t_trim_set(c, 0.0, d);
            v.t_trim_menu(c, 5);
            next();
            Some(0.3)
        }
        1 => {
            if busy(v) {
                return Some(0.2);
            }
            let line = v.t_job().1.unwrap_or_default();
            let secs0 = S.with(|s| s.borrow().secs0);
            copy_checks("Save without sound (the whole video)", &save_dir().join("a_clip (no sound).mp4"), secs0, &line);
            let card = v.t_card_text(c);
            log(&format!("card: {card}"));
            let p = dir().join("a_clip.mp4");
            let (cr, md, h) = S.with(|s| s.borrow().orig);
            chk("... the original untouched", hash(&p) == h && stamps(&p) == (cr, md) && probe(&p).map(|i| i.sound.tracks).unwrap_or(0) == 3, "");
            next();
            Some(0.3)
        }
        2 => {
            if on(v, c, "a_clip.mp4").is_none() {
                return Some(0.3);
            }
            v.t_trim_set(c, 1.0, 5.0);
            v.t_trim_menu(c, 5);
            next();
            Some(0.3)
        }
        3 => {
            if busy(v) {
                return Some(0.2);
            }
            let line = v.t_job().1.unwrap_or_default();
            let out = save_dir().join("a_clip (no sound 2).mp4");
            let i = probe(&out);
            let (s, tr) = i.as_ref().map(|i| (i.seconds, i.sound.tracks)).unwrap_or((0.0, 99));
            log(&format!("the part: {line}"));
            chk("Save without sound (a selected part): 4 s", (s - 4.0).abs() < 0.12, &format!("({s:.3} s)"));
            chk("... no sound track", tr == 0, &format!("({tr})"));
            next();
            Some(0.3)
        }
        // ------------------------------------------------ Replace original without sound (the whole video)
        4 => {
            if on(v, c, "a_clip.mp4").is_none() {
                return Some(0.3);
            }
            let d = S.with(|s| s.borrow().secs0);
            v.t_trim_set(c, 0.0, d);
            v.t_trim_menu(c, 6);
            chk("Replace original without sound asks first", v.t_trim_replace_asked() == Some(true), &format!("({:?})", v.t_trim_replace_asked()));
            chk("... and nothing has started before the answer", !busy(v), "");
            next();
            Some(0.5)
        }
        5 => {
            v.t_trim_replace_answer(c, 0);
            next();
            Some(0.3)
        }
        6 => {
            if busy(v) {
                return Some(0.2);
            }
            let line = v.t_job().1.unwrap_or_default();
            let card = v.t_card_text(c);
            log(&format!("Replace: {line}"));
            log(&format!("Replace card: {card}"));
            let p = dir().join("a_clip.mp4");
            let (cr0, md0, h0) = S.with(|s| s.borrow().orig);
            let secs0 = S.with(|s| s.borrow().secs0);
            let i = probe(&p);
            let (s, tr) = i.as_ref().map(|i| (i.seconds, i.sound.tracks)).unwrap_or((0.0, 99));
            chk("Replace without sound: the same file has no sound track", tr == 0, &format!("({tr})"));
            chk("... the same length", (s - secs0).abs() < 0.12, &format!("({s:.3} of {secs0:.3})"));
            // (a Replace's line reads "replaced: ...": timed from the answer, the swap included)
            let t = since();
            chk("... the picture copied, instantly", line.contains("picture: copied") && !line.contains("encoded as") && t < 2.0, &format!("({t:.2} s from the answer)"));
            chk("... both dates kept", stamps(&p) == (cr0, md0), &format!("({:?} vs {:?})", stamps(&p), (cr0, md0)));
            let binned = S.with(|s| s.borrow().bin.join("a_clip.mp4"));
            chk("... the original is in the Recycle Bin, whole", hash(&binned) == h0, "");
            let left: Vec<String> = std::fs::read_dir(dir()).map(|r| r.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| n.contains(".fv")).collect()).unwrap_or_default();
            chk("... nothing left behind", left.is_empty(), &format!("({left:?})"));
            chk("... the message says so", card.contains("without sound") && card.contains("Recycle Bin"), &format!("({card})"));
            chk("... it stays on screen", v.t_cur_name() == "a_clip.mp4", &v.t_cur_name());
            next();
            Some(1.0)
        }
        // ------------------------------------------------ b_hevc: the picture copied too
        7 => {
            let Some(d) = on(v, c, "b_hevc.mp4") else { return Some(0.3) };
            S.with(|s| s.borrow_mut().secs0 = d);
            v.t_trim_set(c, 0.0, d);
            v.t_trim_menu(c, 5);
            next();
            Some(0.3)
        }
        8 => {
            if busy(v) {
                return Some(0.2);
            }
            let line = v.t_job().1.unwrap_or_default();
            let secs0 = S.with(|s| s.borrow().secs0);
            copy_checks("Save without sound (HEVC)", &save_dir().join("b_hevc (no sound).mp4"), secs0, &line);
            next();
            Some(0.3)
        }
        // ------------------------------------------------ c_nosound: nothing to remove
        9 => {
            if on(v, c, "c_nosound.mp4").is_none() {
                return Some(0.3);
            }
            if since() < 1.5 {
                return Some(0.3);
            }
            let labels = v.t_trim_more_labels(c);
            log(&format!("menu (no sound): {labels:?}"));
            chk("a video without sound: neither row in the menu", !labels.iter().any(|l| l.contains("without sound")) && labels.iter().any(|l| l == "Smaller file"), ""); // (round 5: "Save clip (as it is)" left the menu)
            end(c, "done")
        }
        _ => end(c, "done"),
    }
}

fn end(c: &mut Ctx, why: &str) -> Option<f64> {
    let bad = S.with(|s| s.borrow().bad);
    log(&format!("end ({why}): {}", if bad == 0 { "all ok".to_string() } else { format!("{bad} FAILED") }));
    util::log("test nosound end");
    c.acts.push(Act::Close);
    Some(30.0)
}
