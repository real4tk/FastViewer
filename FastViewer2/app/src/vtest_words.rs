// Clickable words (2.0.0-beta.5). Hidden and silent like every `--test`; run through tests\words.ps1, which makes a
// folder of copies: a_words.mp4 (20 s) with Russian subtitles and their English beside them, b_words.mp4 with English
// ones, an empty add-ons folder, and `--downloads <folder>` with fvdict-data-2.zip in it.
// `--test words`: the whole way 1.34 does it: pointing pauses, away plays on (unless the user paused), the dictionary
//   offered and taken from the copy beside, the card and what it says, Save, underlines, Undo, My words, a word's
//   moment in this and another video, the Anki file, the key W, Esc, another program changing the list.
// `--test wordshots`: pictures only (each look, language and size by the settings given): `--words-at <n>`.
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, App, Ctx};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering::Relaxed};

static BAD: AtomicU32 = AtomicU32::new(0);
static WAIT: AtomicU32 = AtomicU32::new(0);

fn chk(what: &str, ok: bool, detail: &str) {
    if !ok {
        BAD.fetch_add(1, Relaxed);
    }
    util::log(&format!("test words: {what}: {}{}", if ok { "ok" } else { "FAILED" }, if detail.is_empty() { String::new() } else { format!(" {}", detail.replace('\n', " / ")) }));
}
fn end(c: &mut Ctx) -> Option<f64> {
    util::log(&format!("test words: {} things wrong", BAD.load(Relaxed)));
    util::log("test words end");
    crate::dict::stop();
    c.acts.push(Act::Close);
    Some(10.0)
}
fn place(v: &Viewer, c: &mut Ctx, word: &str) -> Option<(f32, f32)> {
    v.t_words_places(c.ui).into_iter().find(|p| p.1 == word).map(|p| (p.2, p.3))
}
fn point(v: &mut Viewer, c: &mut Ctx, word: &str) -> bool {
    let Some((x, y)) = place(v, c, word) else { return false };
    v.t_word_move(c, x - 3.0, y);
    v.t_word_move(c, x, y);
    true
}
fn click(v: &mut Viewer, c: &mut Ctx, word: &str) -> bool {
    point(v, c, word) && place(v, c, word).is_some_and(|(x, y)| v.t_word_press(c, x, y))
}
fn away(v: &mut Viewer, c: &mut Ctx) {
    let h = c.ui.h;
    v.t_word_move(c, 40.0, h * 0.4);
    v.t_word_move(c, 20.0, h * 0.4);
}
fn playing(v: &Viewer) -> bool {
    v.t_player().is_some_and(|p| p.playing())
}
fn at(v: &Viewer) -> f64 {
    v.t_player().map(|p| p.position()).unwrap_or(-1.0)
}
fn card(v: &Viewer, c: &Ctx) -> String {
    v.t_word_card(c.ui).map(|k| k.0).unwrap_or_default()
}
/// Waits for the card (at most ~8 s), then goes on.
fn wait(ok: bool, what: &str) -> Option<bool> {
    if ok {
        WAIT.store(0, Relaxed);
        return Some(true);
    }
    if WAIT.fetch_add(1, Relaxed) > 80 {
        WAIT.store(0, Relaxed);
        chk(what, false, "(waited 8 s)");
        return Some(false);
    }
    None
}

static STEP: AtomicU32 = AtomicU32::new(0);

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    // (waiting steps come back with the same number: own count)
    if step == 1 {
        STEP.store(1, Relaxed);
        BAD.store(0, Relaxed);
    }
    let s = STEP.load(Relaxed);
    let (next, t) = run(v, c, s);
    if next {
        STEP.store(s + 1, Relaxed);
    }
    t
}

fn run(v: &mut Viewer, c: &mut Ctx, s: u32) -> (bool, Option<f64>) {
    let go = |t: f64| (true, Some(t));
    let again = (false, Some(0.1));
    match s {
        1 => {
            if v.t_player().is_none() || v.t_subs_count() == 0 {
                return again;
            }
            v.t_jump(c, 1.2);
            go(0.4)
        }
        2 => {
            if !playing(v) {
                v.t_do(c, "play");
            }
            let w: Vec<String> = v.t_words_places(c.ui).into_iter().map(|p| p.1).collect();
            chk("the line is up", w.iter().any(|w| w == "собака") && w.iter().any(|w| w == "dog"), &format!("{w:?}"));
            chk("no underlines yet", v.t_word_marks(c.ui) == Default::default(), "");
            // a move that isn't one (the line came up under a still pointer)
            let (x, y) = place(v, c, "собака").unwrap_or_default();
            v.t_word_move(c, x, 40.0);
            c.ui.mouse_move(x, y);
            go(0.2)
        }
        3 => {
            chk("point: marked", point(v, c, "собака") && v.t_word_marks(c.ui).hot.is_some_and(|h| !h.0), &format!("{:?}", v.t_word_marks(c.ui)));
            chk("point: paused", !playing(v) && v.t_word_paused(), "");
            chk("the hand over a word", v.cursor_at(c.ui, c.ui.mouse.0, c.ui.mouse.1) == 8, "");
            crate::vtest::shot(c, "words_hover");
            go(0.6)
        }
        4 => {
            chk("still paused while pointing", !playing(v), "");
            away(v, c);
            chk("away: still paused at once", !playing(v), "");
            go(0.6)
        }
        5 => {
            chk("away 0.38 s: plays on, nothing marked", playing(v) && v.t_word_marks(c.ui).hot.is_none(), "");
            v.t_do(c, "play"); // (the user pauses)
            v.t_jump(c, 1.2);
            go(0.4)
        }
        6 => {
            point(v, c, "собака");
            away(v, c);
            go(0.6)
        }
        7 => {
            chk("the user's own pause stays", !playing(v), "");
            // the dictionary isn't there: offered
            chk("click takes the press", click(v, c, "собака"), "");
            chk("no dictionary: offered", v.t_addon_offer() == Some(fvcaptions::AddonId::Dictionary), &v.t_card_text(c));
            crate::vtest::shot(c, "words_offer");
            go(0.4)
        }
        8 => {
            v.t_addon_get(c);
            chk("getting it", v.t_addon_busy(), &v.t_card_text(c));
            away(v, c);
            go(0.5)
        }
        9 => match wait(!card(v, c).is_empty(), "the card opens by itself when it has arrived") {
            None => again,
            Some(_) => {
                let t = card(v, c);
                chk("card: base form, Save, the English line", t.contains("соба́ка") && t.contains("[Save]") && t.contains("dog") && t.contains("English subtitles"), &t);
                crate::vtest::shot(c, "words_card");
                go(0.5)
            }
        },
        10 => {
            // it waits for the pointer: still there
            chk("it stays until the pointer has been there", !card(v, c).is_empty(), "");
            let r = v.t_word_card(c.ui).map(|k| k.1).unwrap_or(crate::util::Rect::new(0.0, 0.0, 0.0, 0.0));
            chk("card inside the window, above the subtitles", r.x >= 11.0 && r.y >= 0.0 && r.x + r.w <= c.ui.w - 11.0 && place(v, c, "собака").is_some_and(|p| r.y + r.h < p.1), &format!("{r:?} in {:?}", (c.ui.w, c.ui.h)));
            chk("Save", v.t_word_do(c, "save"), "");
            chk("Save: the button says so", card(v, c).contains("[Saved]"), "");
            go(0.8)
        }
        11 => {
            let l = crate::words::list();
            let w = l.first().cloned().unwrap_or_default();
            chk("saved: word, line, English line, time, forms", l.len() == 1 && w.lemma == "собака" && w.line.as_deref() == Some("Это моя собака.") && w.line_tr.as_deref() == Some("This is my dog.") && (w.at - 1.0).abs() < 0.01 && w.forms.len() > 5, &format!("{w:?}"));
            let m = v.t_word_marks(c.ui);
            chk("underlined in the line", m.saved.len() == 1 && !m.saved[0].0, &format!("{m:?}"));
            v.t_word_move(c, c.ui.w / 2.0, 10.0);
            let (x, y) = place(v, c, "собака").unwrap_or_default();
            v.t_word_move(c, x, y);
            away(v, c);
            go(0.7)
        }
        12 => {
            chk("away: the card is gone", card(v, c).is_empty(), "");
            v.t_jump(c, 5.2);
            go(0.4)
        }
        13 => {
            let m = v.t_word_marks(c.ui);
            chk("another form (собаку) underlined too", m.saved.len() == 1, &format!("{m:?}"));
            crate::vtest::shot(c, "words_underline");
            // the pointer stays where it is: a click on another word swaps the card
            click(v, c, "стекло");
            go(0.3)
        }
        14 => match wait(!card(v, c).is_empty(), "card for стекло") {
            None => again,
            Some(_) => {
                let t = card(v, c);
                chk("стекло: more readings", t.contains("Could also be"), &t);
                crate::vtest::shot(c, "words_two");
                go(0.4)
            }
        },
        15 => {
            let before = card(v, c);
            chk("the other reading", v.t_word_do(c, "1") && card(v, c) != before, &card(v, c));
            // an English word
            click(v, c, "glass");
            go(0.3)
        }
        16 => match wait(card(v, c).contains("glass"), "card for an English word") {
            None => again,
            Some(_) => {
                let t = card(v, c);
                chk("English word: Russian meanings, the original line", t.contains("Original subtitles") && t.chars().any(|c| ('а'..='я').contains(&c)), &t);
                crate::vtest::shot(c, "words_english");
                chk("Esc closes the card", v.t_key(c, 0x1B, false, false) && card(v, c).is_empty(), "");
                go(0.3)
            }
        },
        17 => {
            // no word there: nothing (and never play / pause)
            let was = playing(v);
            click(v, c, "Собаку");
            v.t_word_do(c, "save");
            chk("a click never plays or pauses", playing(v) == was, "");
            go(0.3)
        }
        18 => match wait(!card(v, c).is_empty(), "card for a form of a saved word") {
            None => again,
            Some(_) => {
                chk("a form of a saved word: Saved", card(v, c).contains("[Saved]"), &card(v, c));
                chk("in this line", card(v, c).contains("in this line"), "");
                v.t_word_do(c, "save");
                chk("taken out", crate::words::count() == 0 && card(v, c).contains("[Save]"), "");
                chk("no Undo card on top of the card", v.t_card_text(c).is_empty(), &v.t_card_text(c));
                v.t_word_do(c, "save");
                chk("Save again: exactly that word back", crate::words::list().first().is_some_and(|w| w.line.as_deref() == Some("Это моя собака.") && w.forms.len() > 5), "");
                v.t_word_do(c, "save");
                away(v, c);
                go(0.4)
            }
        },
        19 => {
            if !card(v, c).is_empty() {
                return again;
            }
            let t = v.t_card_text(c);
            chk("Undo offered when the card has closed", t.contains("собака"), &t);
            crate::vtest::shot(c, "words_undo");
            v.t_word_undo(c);
            chk("Undo: back, with its forms", crate::words::list().first().is_some_and(|w| w.forms.len() > 5), "");
            go(0.7)
        }
        20 => {
            // My words: more of them, one from the other video, one whose video is gone
            let b = v.t_player_file().map(|f| f.with_file_name("b_words.mp4")).unwrap_or_default();
            let gone = PathBuf::from("C:\\not there\\gone.mp4");
            for (l, f, t) in [("cat", b, 3.0), ("lost", gone, 1.0)] {
                let _ = crate::words::add(crate::words::Word { lemma: l.into(), lang: "en".into(), meaning: Some("кошка, кот".into()), line: Some("The cat sits here.".into()), file: Some(f.display().to_string()), at: t, ..Default::default() });
            }
            chk("W opens My words", v.t_key(c, 'W' as u16, false, false) && v.t_words_pane(c.ui).is_some(), "");
            go(0.7)
        }
        21 => {
            let p = v.t_words_pane(c.ui);
            let ok = p.as_ref().is_some_and(|p| p.3 == 3 && p.1.contains("3 words") && p.2[0].starts_with("lost") && p.2[2].contains("соба́ка"));
            chk("My words: 3, newest first", ok, &format!("{p:?}"));
            if let Some((r, ..)) = p {
                chk("the pane inside the window", r.x + r.w <= c.ui.w && r.y + r.h <= c.ui.h, &format!("{r:?}"));
            }
            let row = v.t_words_row_at(c.ui, 1);
            if let Some((r, _, bin)) = row {
                chk("the bin is hidden", !bin, "");
                v.t_word_move(c, r.x + 40.0, r.y + 12.0);
                chk("the bin shows on the row pointed at", v.t_words_row_at(c.ui, 1).is_some_and(|x| x.2) && !v.t_words_row_at(c.ui, 0).is_some_and(|x| x.2), "");
            }
            crate::vtest::shot(c, "words_pane");
            go(0.5)
        }
        22 => {
            chk("a video that is gone: said", v.t_words_pane_do(c, "play", 0) && v.t_words_pane(c.ui).is_some(), "");
            // its moment in this video
            v.t_words_pane_do(c, "play", 2);
            go(0.4)
        }
        23 => {
            let t = at(v);
            chk("this video: at the word's moment, playing", playing(v) && (0.5..1.8).contains(&t), &format!("({t:.2} s)"));
            v.t_words_pane_do(c, "export", 0);
            let a = std::fs::read_to_string(PathBuf::from(util::arg("--save-to").unwrap_or_default()).join("FastViewer words.txt")).unwrap_or_default();
            chk("Anki file", a.lines().filter(|l| !l.starts_with('#')).count() == 3 && a.contains("собака"), &a);
            // the other video
            v.t_words_pane_do(c, "play", 1);
            go(1.2)
        }
        24 => {
            let t = at(v);
            let f = v.t_player_file().map(|f| f.display().to_string()).unwrap_or_default();
            chk("the other video opens at the moment, playing", f.ends_with("b_words.mp4") && playing(v) && (2.4..5.5).contains(&t), &format!("({f}, {t:.2} s)"));
            chk("My words stays open", v.t_words_pane(c.ui).is_some(), "");
            // Delete on a row
            let id = v.t_words_row_at(c.ui, 0).map(|r| r.1);
            c.ui.set_focus(id);
            let taken = v.t_key(c, 0x2E, false, false);
            v.t_words_settle(c);
            chk("Delete takes the word out", taken && crate::words::count() == 2, &format!("{}", crate::words::count()));
            let file = crate::words::path();
            // 1.34 (another program) writes a word
            let mut text = std::fs::read_to_string(&file).unwrap_or_default();
            text.push_str("{\"word\":\"дом\",\"lemma\":\"дом\",\"shown\":\"дом\",\"lang\":\"ru\",\"kind\":null,\"meaning\":\"house\",\"meaningLang\":\"en\",\"line\":null,\"lineTr\":null,\"file\":null,\"at\":0,\"added\":\"2026-12-21 10:00\",\"forms\":[]}\r\n");
            let _ = std::fs::write(&file, text);
            std::thread::sleep(std::time::Duration::from_millis(30));
            v.t_words_sync();
            go(0.5)
        }
        25 => {
            let p = v.t_words_pane(c.ui);
            chk("a word 1.34 saved appears", p.as_ref().is_some_and(|p| p.3 == 3 && p.2[0].starts_with("дом")), &format!("{p:?}"));
            chk("Esc closes My words", v.t_key(c, 0x1B, false, false) && v.t_words_pane(c.ui).is_none(), "");
            v.t_jump(c, 1.2);
            go(0.5)
        }
        26 => {
            // English subtitles without another language: the line needs a translator
            click(v, c, "house");
            go(0.3)
        }
        27 => match wait(!card(v, c).is_empty(), "card in a file with one language") {
            None => again,
            Some(_) => {
                chk("no translator: says what to do", card(v, c).contains("Settings"), &card(v, c));
                crate::vtest::shot(c, "words_oneline");
                go(0.4)
            }
        },
        28 => {
            // another file while the card is open: nothing is left
            v.t_do(c, "previous");
            chk("another file: no card", card(v, c).is_empty() && !v.t_word_paused(), "");
            go(1.0)
        }
        _ => (true, end(c)),
    }
}

/// Pictures: the card for one word, with the pane (`--words-pane`), or Settings' group (`--words-set <page>`).
pub fn shots(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let name = util::arg("--name").unwrap_or_else(|| "x".into());
    let word = util::arg("--word").unwrap_or_else(|| "собака".into());
    match step {
        1 => {
            if v.t_player().is_none() || v.t_subs_count() == 0 {
                return None;
            }
            v.t_jump(c, util::arg("--at").and_then(|a| a.parse().ok()).unwrap_or(1.2));
            Some(0.6)
        }
        2 => {
            WAIT.store(0, Relaxed);
            click(v, c, &word);
            Some(1.5)
        }
        3 => {
            util::log(&format!("test wordshots: card {}", card(v, c).replace('\n', " / ")));
            crate::vtest::shot(c, &format!("{name}_card"));
            Some(0.5)
        }
        4 => {
            v.t_word_do(c, "save");
            v.t_key(c, 0x1B, false, false);
            v.t_key(c, 'W' as u16, false, false);
            Some(0.8)
        }
        5 => {
            if let Some((r, ..)) = v.t_words_row_at(c.ui, 0) {
                v.t_word_move(c, r.x + 40.0, r.y + 12.0);
            }
            crate::vtest::shot(c, &format!("{name}_pane"));
            Some(0.5)
        }
        6 => {
            v.t_settings_open_at(c, "set.learn");
            Some(1.2)
        }
        7 => {
            v.t_settings_open_at(c, "set.learn");
            Some(0.5)
        }
        8 => {
            util::log(&format!("test wordshots: settings open {}", v.t_settings_open()));
            crate::vtest::shot(c, &format!("{name}_set"));
            Some(1.0)
        }
        _ => {
            util::log("test wordshots end");
            crate::dict::stop();
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}

fn size(c: &mut Ctx, w: f64, h: f64) {
    let s = c.ui.scale as f64;
    let (pw, ph) = ((w * s).round() as i32, (h * s).round() as i32);
    c.acts.push(Act::Call(Box::new(move |hw| unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOZORDER, SetWindowPos};
        let _ = SetWindowPos(hw, None, 0, 0, pw, ph, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    })));
}

static STOPPED: std::sync::Mutex<Option<Result<String, String>>> = std::sync::Mutex::new(None);

/// `--test wordsline` (words.ps1 -Line): the whole line translated: Yandex (a small server on this PC stands in for it:
/// tests\fake-yandex.py), its key and its refusals, then the translator on this PC; the card in small windows.
pub fn line(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    if step == 1 {
        STEP.store(1, Relaxed);
        BAD.store(0, Relaxed);
    }
    let s = STEP.load(Relaxed);
    let (next, t) = line_run(v, c, s);
    if next {
        STEP.store(s + 1, Relaxed);
    }
    t
}

fn line_run(v: &mut Viewer, c: &mut Ctx, s: u32) -> (bool, Option<f64>) {
    let go = |t: f64| (true, Some(t));
    let again = (false, Some(0.1));
    let inside = |v: &Viewer, c: &Ctx| v.t_word_card(c.ui).is_some_and(|k| k.1.x >= 0.0 && k.1.y >= -0.5 && k.1.x + k.1.w <= c.ui.w && k.1.y + k.1.h <= c.ui.h && k.1.h >= 60.0);
    match s {
        1 => {
            if v.t_player().is_none() || v.t_subs_count() == 0 {
                return again;
            }
            v.t_jump(c, 1.2);
            go(0.4)
        }
        2 => {
            v.t_line_set("lineEngine", "1");
            click(v, c, "собака");
            go(0.2)
        }
        3 => match wait(!card(v, c).is_empty(), "card") {
            None => again,
            Some(_) => {
                chk("Yandex without a key: says where", card(v, c).contains("Yandex key"), &card(v, c));
                v.set_yandex_key("TEST-KEY-1");
                let kept = v.t_line_get("yandexKey");
                chk("the key is kept encrypted", !kept.is_empty() && !kept.contains("TEST") && v.yandex_key() == "TEST-KEY-1", &format!("{} letters", kept.len()));
                v.t_key(c, 0x1B, false, false);
                click(v, c, "собака");
                go(0.2)
            }
        },
        4 => match wait(card(v, c).contains("from the server"), "Yandex's line") {
            None => again,
            Some(ok) => {
                chk("Yandex: the line and its source", ok && card(v, c).contains("Yandex Translate"), &card(v, c));
                v.t_word_do(c, "save");
                chk("saved with the line's translation", crate::words::list().first().is_some_and(|w| w.line_tr.as_deref() == Some("from the server: This is my dog")), "");
                v.t_key(c, 0x1B, false, false);
                v.set_yandex_key("BAD-KEY");
                v.t_jump(c, 5.2);
                go(0.4)
            }
        },
        5 => {
            click(v, c, "стекло");
            go(0.3)
        }
        6 => match wait(card(v, c).contains("refused") || card(v, c).contains("key"), "a refused key is said") {
            None => again,
            Some(_) => {
                chk("a refused key", !card(v, c).contains("Translating"), &card(v, c));
                v.t_key(c, 0x1B, false, false);
                v.t_line_set("lineEngine", "0");
                click(v, c, "стекло");
                go(0.3)
            }
        },
        7 => {
            // (the translator starts once: up to 30 s)
            let t = card(v, c);
            if t.contains("Translating") || t.is_empty() {
                if WAIT.fetch_add(1, Relaxed) < 120 {
                    return (false, Some(0.25));
                }
            }
            WAIT.store(0, Relaxed);
            chk("translated on this PC", t.contains("Translated on this PC") && t.to_lowercase().contains("glass"), &t);
            go(0.4)
        }
        20 => {
            // Remove while the translator loads: nothing waits, and the one asking gets an error, not a new translator
            crate::dict::stop_translator();
            *STOPPED.lock().unwrap() = None;
            let addons = v.t_addons();
            let _ = std::thread::spawn(move || {
                let r = crate::dict::on_this_pc(&addons, "Сегодня хорошая погода.", "en");
                *STOPPED.lock().unwrap() = Some(r);
            });
            go(0.25)
        }
        21 => {
            let t0 = std::time::Instant::now();
            crate::dict::stop_translator();
            let ms = t0.elapsed().as_millis();
            chk("ending the translator while it loads", ms < 500 && STOPPED.lock().unwrap().is_none(), &format!("{ms} ms"));
            WAIT.store(0, Relaxed);
            go(0.1)
        }
        22 => match wait({ let g = STOPPED.lock().unwrap(); g.is_some() }, "the one asking is told") {
            None => again,
            Some(_) => {
                let r = STOPPED.lock().unwrap().take();
                chk("... with an error, and nothing runs", r.as_ref().is_some_and(|r| r.is_err()) && !crate::dict::translator_running(), &format!("{r:?}"));
                go(0.1)
            }
        },
        23 => (true, end(c)),
        8 => {
            chk("the meaning that fits is marked", card(v, c).contains("glass <fits>"), "");
            crate::vtest::shot(c, "line_pc");
            go(0.4)
        }
        9..=14 => {
            let sizes = [(640.0, 480.0), (500.0, 400.0), (400.0, 300.0)];
            let (w, h) = sizes[((s - 9) / 2) as usize];
            if s % 2 == 1 {
                size(c, w, h);
                return go(0.5);
            }
            chk(&format!("{w} x {h}: the card inside the window"), inside(v, c), &format!("{:?}", v.t_word_card(c.ui).map(|k| k.1)));
            crate::vtest::shot(c, &format!("line_{w}"));
            go(0.4)
        }
        15 => {
            v.t_key(c, 0x1B, false, false);
            v.t_do(c, "words");
            go(0.7)
        }
        16 => {
            let r = v.t_words_pane(c.ui).map(|p| p.0);
            chk("400 x 300: My words inside the window", r.is_some_and(|r| r.x >= 0.0 && r.x + r.w <= c.ui.w && r.y + r.h <= c.ui.h), &format!("{r:?}"));
            crate::vtest::shot(c, "line_pane");
            go(0.5)
        }
        17 => {
            v.t_do(c, "fullscreen");
            go(1.0)
        }
        18 => {
            chk("full screen closes My words", v.t_words_pane(c.ui).is_none(), "");
            crate::vtest::shot(c, "line_full");
            go(0.4)
        }
        19 => {
            v.t_do(c, "fullscreen");
            go(0.5)
        }
        _ => (true, end(c)),
    }
}

/// `--test wordsgone` (words.ps1 -Gone): an older dictionary is there and the server has no file (404): what is said, and
/// that the older one keeps working. Settings in a small window.
pub fn gone(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    if step == 1 {
        STEP.store(1, Relaxed);
        BAD.store(0, Relaxed);
    }
    let s = STEP.load(Relaxed);
    let (next, t) = gone_run(v, c, s);
    if next {
        STEP.store(s + 1, Relaxed);
    }
    t
}

fn gone_run(v: &mut Viewer, c: &mut Ctx, s: u32) -> (bool, Option<f64>) {
    let go = |t: f64| (true, Some(t));
    let again = (false, Some(0.1));
    match s {
        1 => {
            if v.t_player().is_none() || v.t_subs_count() == 0 {
                return again;
            }
            v.t_jump(c, 1.2);
            size(c, 500.0, 420.0);
            go(0.6)
        }
        2 | 3 => {
            v.t_settings_open_at(c, "set.learn");
            go(0.8)
        }
        4 => {
            crate::vtest::shot(c, "gone_set");
            go(0.4)
        }
        5 => {
            v.t_key(c, 0x1B, false, false);
            v.t_jump(c, 1.2);
            go(0.6)
        }
        6 => {
            click(v, c, "собака");
            go(0.8)
        }
        7 => {
            chk("an older dictionary: the new one is offered", v.t_addon_offer() == Some(fvcaptions::AddonId::Dictionary), &format!("{} / {}", v.t_card_text(c), card(v, c)));
            crate::vtest::shot(c, "gone_offer");
            go(0.4)
        }
        8 => {
            v.t_addon_get(c);
            go(0.3)
        }
        9 => match wait(!v.t_addon_busy(), "the download ends") {
            None => again,
            Some(_) => go(0.4),
        },
        10 => {
            chk("404: said in plain words", !v.t_card_text(c).is_empty(), &format!("card {:?}, toast {:?}", v.t_card_text(c), c.ui.t_toast_text()));
            crate::vtest::shot(c, "gone_404");
            go(0.4)
        }
        _ => (true, end(c)),
    }
}

/// `--test wordslint` (words.ps1 -Lint): the card, My words and Settings' group in every look (`--looks a,b`) and window
/// size (`--sizes 1100x700,..`), one language and one mode a run: Ui::lint's findings are logged, a picture of each.
pub fn lint_all(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let looks = util::arg("--looks").unwrap_or_else(|| "Halo,Ink,Glass,Photos,Clean,Midnight,Neutral,Custom".into());
    let sizes = util::arg("--sizes").unwrap_or_else(|| "1100x700,560x660,400x300".into());
    let looks: Vec<&str> = looks.split(',').collect();
    let sizes: Vec<(f64, f64)> = sizes.split(',').filter_map(|s| s.split_once('x')).filter_map(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))).collect();
    if step == 1 {
        STEP.store(0, Relaxed);
        BAD.store(0, Relaxed);
        return if v.t_player().is_none() || v.t_subs_count() == 0 { None } else { Some(0.3) };
    }
    let s = STEP.load(Relaxed) as usize;
    let (n, part) = (s / 7, s % 7);
    let Some(&(w, h)) = sizes.get(n % sizes.len()).filter(|_| n < looks.len() * sizes.len()) else { return end(c) };
    let look = looks[n / sizes.len()];
    let name = format!("{look}_{w}x{h}");
    let mut check = |c: &mut Ctx, what: &str| {
        for f in c.ui.lint() {
            // (the card lies over the bars like a menu does)
            if (f.starts_with("COVERED") || f.starts_with("OVERLAP")) && f.contains(&format!("in '{}'", fvlang::t("words.card"))) {
                continue;
            }
            util::log(&format!("test wordslint: {name} {what}: {f}"));
            BAD.fetch_add(1, Relaxed);
        }
        crate::vtest::shot(c, &format!("{name}_{what}"));
    };
    let t = match part {
        0 => {
            v.t_set_look(c, look);
            size(c, w, h);
            0.5
        }
        1 => {
            v.t_jump(c, 5.2);
            WAIT.store(0, Relaxed);
            0.4
        }
        2 => {
            click(v, c, "стекло");
            0.7
        }
        3 => {
            if card(v, c).is_empty() && WAIT.fetch_add(1, Relaxed) < 30 {
                return Some(0.1);
            }
            chk(&format!("{name}: a card"), !card(v, c).is_empty(), "");
            check(c, "card");
            if crate::words::list().is_empty() {
                v.t_word_do(c, "save");
            }
            0.4
        }
        4 => {
            v.t_key(c, 0x1B, false, false);
            away(v, c);
            v.t_do(c, "words");
            0.7
        }
        5 => {
            chk(&format!("{name}: My words"), v.t_words_pane(c.ui).is_some(), "");
            check(c, "pane");
            0.2
        }
        _ => {
            // (a step of its own: the picture is made with the next frame)
            v.t_do(c, "words");
            0.4
        }
    };
    STEP.store(s as u32 + 1, Relaxed);
    Some(t)
}

/// `--test wordsround` (words.ps1 -Round): what the review of 21 Dec 2026 found, each as the user would meet it.
pub fn round(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    if step == 1 {
        STEP.store(1, Relaxed);
        BAD.store(0, Relaxed);
    }
    let s = STEP.load(Relaxed);
    let (next, t) = round_run(v, c, s);
    if next {
        STEP.store(s + 1, Relaxed);
    }
    t
}

fn round_run(v: &mut Viewer, c: &mut Ctx, s: u32) -> (bool, Option<f64>) {
    let go = |t: f64| (true, Some(t));
    let again = (false, Some(0.1));
    match s {
        1 => {
            if v.t_player().is_none() || v.t_subs_count() == 0 {
                return again;
            }
            v.t_jump(c, 1.2);
            if !playing(v) {
                v.t_do(c, "play");
            }
            go(0.4)
        }
        2 => {
            // the line comes up under a pointer that lies still, then a click without any move
            let (x, y) = place(v, c, "собака").unwrap_or_default();
            c.ui.mouse_move(x, y);
            v.t_word_press_still(c, x, y);
            let at = format!("собака at {x:.0},{y:.0}, words on screen {:?}, video at {:.2}", v.t_words_places(c.ui).iter().map(|p| p.1.clone()).collect::<Vec<_>>(), v.t_player().map_or(-1.0, |p| p.position()));
            chk("a click without a move: paused", !playing(v) && v.t_word_paused(), &at);
            go(0.3)
        }
        3 => match wait(!card(v, c).is_empty(), "a click without a move opens the card") {
            None => again,
            Some(_) => {
                // Save with the mouse keeps the focus on the button: Space plays / pauses, it doesn't press it again
                v.t_word_do(c, "save");
                chk("saved", crate::words::count() == 1, "");
                let id = v.t_word_btn("save");
                c.ui.set_focus(id);
                c.ui.focus_visible = false;
                chk("Space after a mouse click is for the video", v.takes_key(c.ui, 0x20), "");
                c.ui.focus_visible = true;
                chk("Space with the focus ring is for the button", !v.takes_key(c.ui, 0x20), "");
                c.ui.focus_visible = false;
                // the same word once more, as another window or 1.34 could have saved it
                let w = crate::words::list().remove(0);
                let _ = crate::words::add(w);
                chk("a saved word is never saved twice", crate::words::count() == 1 && std::fs::read_to_string(crate::words::path()).unwrap_or_default().lines().count() == 1, "");
                // G with the card open: the video waits behind the grid ...
                v.t_do(c, "grid");
                go(0.8)
            }
        },
        4 => {
            chk("behind All files the video waits", !playing(v) && card(v, c).is_empty(), "");
            v.t_do(c, "grid");
            go(0.8)
        }
        5 => {
            chk("... and plays on after it", playing(v), "");
            // the file can't be written: said, nothing lost, Undo stays possible
            v.t_jump(c, 1.2);
            click(v, c, "собака");
            go(0.6)
        }
        6 => match wait(!card(v, c).is_empty(), "the card again") {
            None => again,
            Some(_) => {
                v.t_word_do(c, "save");
                chk("taken out", crate::words::count() == 0, "");
                v.t_key(c, 0x1B, false, false);
                go(0.4)
            }
        },
        7 => {
            chk("Undo offered", v.t_card_text(c).contains("собака"), &v.t_card_text(c));
            // (another program holds the file)
            use std::os::windows::fs::OpenOptionsExt;
            let held = std::fs::OpenOptions::new().read(true).share_mode(1).open(crate::words::path());
            let t0 = std::time::Instant::now();
            v.t_word_undo_now(c);
            let ms = t0.elapsed().as_secs_f64() * 1000.0;
            chk("the window isn't held up while the file is", ms < 15.0, &format!("{ms:.1} ms"));
            v.t_words_settle(c);
            chk("not written: Undo is offered again", held.is_ok() && crate::words::count() == 0 && v.t_card_text(c).contains("собака"), &format!("{} / {:?}", v.t_card_text(c), c.ui.t_toast_text()));
            drop(held);
            v.t_word_undo(c);
            chk("Undo now works", crate::words::count() == 1, "");
            go(0.4)
        }
        8 => {
            // the dictionary ended while it is asked (Remove, Update): nothing waits, the next question starts it again
            let started = crate::dict::STARTED.load(Relaxed);
            let t0 = std::time::Instant::now();
            crate::dict::stop();
            chk("ending the dictionary waits for nothing", t0.elapsed().as_millis() < 200, &format!("{} ms", t0.elapsed().as_millis()));
            click(v, c, "собака");
            chk("(it was started before)", started > 0, "");
            go(0.4)
        }
        9 => match wait(!card(v, c).is_empty(), "the dictionary comes back by itself") {
            None => again,
            Some(_) => {
                v.t_key(c, 0x1B, false, false);
                // with the words off a click on the subtitles is a click on the video
                v.t_line_set("learnWords", "0");
                let (x, y) = place(v, c, "собака").unwrap_or_default();
                let hit = c.ui.hit(x, y).is_none_or(|h| !c.ui.interactive(h));
                chk("words off: the click goes to the video", hit && !v.takes_press(c.ui, x, y), "");
                v.t_line_set("learnWords", "1");
                go(0.3)
            }
        },
        // what opens over the word card stays above it: tooltips, menus, My words (22 Dec 2026; `--card-over-old`)
        10 => {
            click(v, c, "собака");
            go(0.5)
        }
        11 => match wait(!card(v, c).is_empty(), "the card once more") {
            None => again,
            Some(_) => {
                chk("over the card: menus and tooltips", c.ui.t_overlay_on_top(), "");
                let id = v.t_word_btn("save");
                if let Some(id) = id {
                    c.ui.t_show_tip(id);
                }
                chk("a tooltip is on top", c.ui.t_overlay_on_top() && c.ui.t_tip_text().is_some(), &format!("{:?}", c.ui.t_tip_text()));
                crate::vtest::shot(c, "tip-over-card");
                go(0.5)
            }
        },
        12 => {
            v.t_do(c, "more");
            chk("a menu is on top", c.ui.t_overlay_on_top(), "");
            go(0.4)
        }
        13 => {
            v.t_key(c, 0x1B, false, false);
            v.t_do(c, "words");
            go(0.6)
        }
        14 => {
            chk("with My words open", c.ui.t_overlay_on_top(), "");
            v.t_do(c, "words");
            v.t_key(c, 0x1B, false, false);
            go(0.4)
        }
        15 => {
            chk("after the card closed", c.ui.t_overlay_on_top(), "");
            go(0.1)
        }
        _ => (true, end(c)),
    }
}
