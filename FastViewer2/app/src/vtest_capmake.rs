// `--test capmake` (-File capmake\film30.mp4 -Extra "--captions-store <empty folder>"): "Make captions
// automatically" end to end with the real add-ons on this PC (1.x's folders): the card shows the steps and a filling
// line, lines show on the video while the rest is written, the finished list replaces them and is kept in the store;
// "Translate to English" fills in the English (kept too); "Make the captions again" + Cancel puts the ones made before
// back. `--test capmake` with `--addons <empty folder>` instead: the download offer appears (Whisper, 1.x's words).
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Mutex;

static BAD: AtomicU32 = AtomicU32::new(0);
static LIVE_MAX: AtomicUsize = AtomicUsize::new(0);
static WAITED: AtomicU32 = AtomicU32::new(0);
static MADE: AtomicUsize = AtomicUsize::new(0);
static CARDS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn chk(what: &str, ok: bool, detail: &str) {
    if !ok {
        BAD.fetch_add(1, Ordering::Relaxed);
    }
    util::log(&format!("test capmake: {what}: {}{}", if ok { "ok" } else { "FAILED" }, if detail.is_empty() { String::new() } else { format!(" {detail}") }));
}

fn note_card(v: &Viewer, c: &Ctx) {
    let t = v.t_card_text(c);
    let mut cards = CARDS.lock().unwrap();
    // one line per step (the percent left out)
    let step = t.split("  ").next().unwrap_or("").to_string();
    if !step.is_empty() && cards.last() != Some(&step) {
        util::log(&format!("test capmake: card: {t}"));
        cards.push(step);
    }
}

fn end(c: &mut Ctx) -> Option<f64> {
    let b = BAD.load(Ordering::Relaxed);
    util::log(&format!("test capmake: {b} things wrong"));
    util::log("test capmake end");
    c.acts.push(Act::Close);
    Some(10.0)
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let no_addons = util::arg("--addons").is_some() && util::arg("--addon-source").is_none();
    match step {
        1 => {
            BAD.store(0, Ordering::Relaxed);
            if v.t_player().is_none() {
                return None;
            }
            Some(1.0)
        }
        2 => {
            chk("no subtitles yet", v.t_subs_count() == 0, &format!("(got {})", v.t_subs_count()));
            v.t_cap_make(c);
            if no_addons {
                let off = v.t_addon_offer();
                let t = v.t_card_text(c);
                chk("Whisper missing: its download is offered", off == Some(fvcaptions::AddonId::Whisper) && t.contains("Automatic captions need a one-time download of 190 MB") && t.contains("After that, they work offline."), &format!("({off:?}, {t:?}; buttons {})", v.t_card_buttons(c.ui)));
                chk("nothing running", !v.t_cap_running(), "");
                return end(c);
            }
            chk("a job runs", v.t_cap_running(), "");
            WAITED.store(0, Ordering::Relaxed);
            Some(0.3)
        }
        3 => {
            // while it is written
            if v.t_cap_running() {
                note_card(v, c);
                LIVE_MAX.fetch_max(v.t_subs_count(), Ordering::Relaxed);
                if WAITED.fetch_add(1, Ordering::Relaxed) > 900 {
                    chk("done within 4.5 minutes", false, "");
                    return end(c);
                }
                return None;
            }
            Some(0.3)
        }
        4 => {
            let last = v.t_cap_last().unwrap_or_default();
            let n = v.t_subs_count();
            MADE.store(n, Ordering::Relaxed);
            let t = v.t_card_text(c);
            chk("done", last.starts_with("done:") && n > 3, &format!("({last}; {n} lines)"));
            chk("lines showed while the rest was written", LIVE_MAX.load(Ordering::Relaxed) > 0, &format!("({} at most before the end)", LIVE_MAX.load(Ordering::Relaxed)));
            let cards = CARDS.lock().unwrap().clone();
            chk("the card told the steps", cards.iter().any(|s| s.starts_with("Making captions")), &format!("({cards:?})"));
            chk("1.x's message", t == format!("Captions ready ({n} lines). Saved for next time."), &format!("({t:?})"));
            let store = util::arg("--captions-store").map(std::path::PathBuf::from);
            let kept = store.as_ref().and_then(|d| std::fs::read_dir(d).ok()).map(|r| r.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "srt")).count()).unwrap_or(0);
            chk("kept in the store", kept >= 1, &format!("({kept} .srt in {store:?})"));
            let (o, _, _, _) = v.t_subs(c.ui);
            util::log(&format!("test capmake: shown now: {o:?}"));
            v.t_cap_translate(c);
            chk("translating", v.t_cap_running(), "");
            CARDS.lock().unwrap().clear();
            WAITED.store(0, Ordering::Relaxed);
            Some(0.3)
        }
        5 => {
            if v.t_cap_running() {
                note_card(v, c);
                if WAITED.fetch_add(1, Ordering::Relaxed) > 1200 {
                    chk("translated within 6 minutes", false, "");
                    return end(c);
                }
                return None;
            }
            Some(0.3)
        }
        6 => {
            let last = v.t_cap_last().unwrap_or_default();
            let en = v.t_subs_english();
            let t = v.t_card_text(c);
            chk("translated", last.starts_with("translated") && en > 0, &format!("({last}; {en} lines with English; card {t:?})"));
            chk("1.x's message", t.starts_with("English subtitles ready (") && t.ends_with("lines). Saved for next time."), &format!("({t:?})"));
            let store = util::arg("--captions-store").map(std::path::PathBuf::from);
            let kept = store.as_ref().and_then(|d| std::fs::read_dir(d).ok()).map(|r| r.flatten().filter(|e| e.file_name().to_string_lossy().ends_with(".en.srt")).count()).unwrap_or(0);
            chk("English kept in the store", kept == 1, &format!("({kept})"));
            // made again, then cancelled: the ones made before come back
            v.t_cap_make(c);
            chk("made again: runs", v.t_cap_running(), "");
            Some(2.5)
        }
        7 => {
            v.t_cap_cancel(c);
            WAITED.store(0, Ordering::Relaxed);
            Some(0.3)
        }
        8 => {
            if v.t_cap_running() {
                if WAITED.fetch_add(1, Ordering::Relaxed) > 100 {
                    chk("Cancel stops within 5 s", false, "");
                    return end(c);
                }
                return None;
            }
            Some(1.0)
        }
        9 => {
            let last = v.t_cap_last().unwrap_or_default();
            let t = v.t_card_text(c);
            let n = v.t_subs_count();
            chk("cancelled", last == "cancelled" && t == "Canceled.", &format!("({last}; {t:?})"));
            chk("the captions made before are back", n == MADE.load(Ordering::Relaxed), &format!("({n} lines, {} before)", MADE.load(Ordering::Relaxed)));
            chk("with their English", v.t_subs_english() > 0, "");
            end(c)
        }
        _ => Some(1.0),
    }
}
