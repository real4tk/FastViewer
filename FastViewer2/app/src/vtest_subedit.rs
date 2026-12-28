// `--test subedit` (phase 4c chat 2): the subtitle editor, as 1.x's --case subedit did, on COPIES (tests\subedit.ps1
// copies tests\subs\a_clip.mp4 + a_clip.srt and c_clip.mp4 into a scratch folder; Save writes over that copy).
// Hidden and silent. Checks: Ctrl+E opens the pane with the file's lines, the picture moves left beside it (the
// pane covers no picture) and the subtitles centre on the picture; picking a row goes there; typing in the line's
// box (several lines: Enter) shows at once over the video; - / + / Shift (0.5 s) / Now; Shift all and its total;
// Undo; Add line here (the box gets the focus); Merge with next; Delete; Esc leaves the box, then the pane, and
// unsaved changes stay this session with the card offering Save as; reopened they are still "changed"; Save asks
// once more and writes the .srt (read back); Save as writes "<name> (edited).srt"; next / previous file are off
// while it is open; a video without subtitles: "Write subtitles", Add line here, Save = Save as.
use crate::ui::Ev;
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::sync::atomic::{AtomicU32, Ordering};
use windows::Win32::UI::Input::KeyboardAndMouse::*;

static BAD: AtomicU32 = AtomicU32::new(0);

fn chk(what: &str, ok: bool, detail: &str) {
    if !ok {
        BAD.fetch_add(1, Ordering::Relaxed);
    }
    util::log(&format!("test subedit: {what}: {}{}", if ok { "ok" } else { "FAILED" }, if detail.is_empty() { String::new() } else { format!(" {detail}") }));
}

fn pos(v: &Viewer) -> f64 {
    v.t_player().map(|p| p.position()).unwrap_or(-1.0)
}

fn click(v: &mut Viewer, c: &mut Ctx, name: &str, nth: usize) -> bool {
    match v.t_subed_node(c.ui, name, nth) {
        Some(id) => {
            if !c.ui.n(id).enabled {
                util::log(&format!("test subedit: (\"{name}\" is not enabled)"));
                return false;
            }
            v.t_subed_event(c, Ev::Click(id))
        }
        None => {
            util::log(&format!("test subedit: (no \"{name}\" in the pane)"));
            false
        }
    }
}

fn typed(c: &mut Ctx, id: usize, s: &str) {
    c.ui.set_focus(Some(id));
    for ch in s.chars() {
        if ch == '\n' {
            c.ui.key_down(VK_RETURN.0, false, false);
        } else {
            c.ui.char_in(ch);
        }
    }
}

fn texts(v: &Viewer) -> Vec<(f64, f64, String)> {
    v.t_subed_cues().iter().map(|c| ((c.from * 100.0).round() / 100.0, (c.to * 100.0).round() / 100.0, c.text.clone())).collect()
}

/// `--test subeditvtt` (READINESS B2, 19 Dec 2026): a video with only "<name>.vtt" beside it; one word changed,
/// Save + Replace: the file must still be WebVTT (it was written as SubRip: "1", "00:00:01,000 --> ...").
/// tests\release\subeditvtt.ps1 runs it on a copy. `--vtt-old` = before.
pub fn script_vtt(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let path = v.t_cur_path();
    let vtt = path.with_extension("vtt");
    match step {
        1 => {
            BAD.store(0, Ordering::Relaxed);
            if v.t_player().is_none() || v.t_subs_count() == 0 {
                return None;
            }
            Some(0.5)
        }
        2 => {
            v.t_do(c, "editSubs");
            Some(0.8)
        }
        3 => {
            let s = v.t_subed(c.ui);
            chk("open on the .vtt", s.as_ref().is_some_and(|s| s.0 > 0 && s.2.contains(".vtt")), &format!("{s:?}"));
            let Some((_, text, _)) = v.t_subed_ids() else { return Some(0.0) };
            if let crate::ui::Kind::TextBox(tb) = &mut c.ui.nm(text).kind {
                tb.caret = tb.text.len();
                tb.anchor = tb.caret;
            }
            typed(c, text, " edited");
            Some(0.3)
        }
        4 => {
            v.t_subed_key(c, VK_ESCAPE.0, false, false);
            click(v, c, "Save", 0);
            click(v, c, "Replace the file?", 0);
            Some(0.6)
        }
        5 => {
            let t = std::fs::read_to_string(&vtt).unwrap_or_default();
            let t = t.trim_start_matches('\u{FEFF}');
            chk("the .vtt is still WebVTT", t.starts_with("WEBVTT"), &format!("({:?})", t.chars().take(40).collect::<String>()));
            chk("its times use a dot", t.contains(" --> ") && !t.contains(",000 -->"), "");
            chk("the change is in it", t.contains("edited"), "");
            let back = fvcaptions::subs::load(&vtt).map(|l| l.cues.len()).unwrap_or(0);
            chk("it reads back as subtitles", back > 0, &format!("({back} lines)"));
            chk("no .srt was made beside it", !path.with_extension("srt").exists(), "");
            v.t_do(c, "editSubs");
            Some(0.3)
        }
        _ => {
            util::log(&format!("test subeditvtt: done, {} FAILED", BAD.load(Ordering::Relaxed)));
            c.acts.push(Act::Close);
            Some(10.0)
        }
    }
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let save_to = util::arg("--save-to").unwrap_or_default();
    let dir = v.t_cur_path().parent().map(|d| d.to_path_buf()).unwrap_or_default();
    match step {
        1 => {
            BAD.store(0, Ordering::Relaxed);
            if v.t_player().is_none() || v.t_subs_count() == 0 {
                return None;
            }
            Some(0.5)
        }
        2 => {
            v.t_bars(c.ui, false);
            v.t_jump(c, 1.5);
            let before = v.t_stage_rect(c.ui);
            chk("Ctrl+E is the key", v.t_keyt("editSubs") == "Ctrl+E", &v.t_keyt("editSubs"));
            v.t_do(c, "editSubs");
            util::log(&format!("test subedit: stage before {before:?}"));
            Some(0.8)
        }
        3 => {
            let s = v.t_subed(c.ui);
            chk("open: 3 lines, a_clip.srt, Save off", s.as_ref().is_some_and(|s| s.0 == 3 && s.2.starts_with("a_clip.srt") && s.2.contains("3 lines") && !s.4), &format!("{s:?}"));
            if c.ui.layout_dirty {
                c.ui.layout();
            }
            let pane = v.t_subed_pane().map(|p| c.ui.n(p).rect);
            let stage = v.t_stage_rect(c.ui);
            chk("the picture moves left beside the pane", pane.is_some_and(|p| stage.r() <= p.x + 0.5 && p.r() <= c.ui.w - 10.0 && p.w >= 260.0 && p.w <= 360.0), &format!("(stage {stage:?}, pane {pane:?})"));
            let (o, _, _, r) = v.t_subs(c.ui);
            chk("the subtitles centre on the picture", o == "Привет, мир" && r.is_some_and(|r| (r.x + r.w / 2.0 - (stage.x + stage.w / 2.0)).abs() < 3.0 && pane.is_some_and(|p| r.r() <= p.x)), &format!("({o:?} {r:?})"));
            crate::vtest::shot(c, "subedit_open");
            // pick the second line: the video goes there
            let (list, _, _) = v.t_subed_ids().unwrap();
            v.t_subed_event(c, Ev::Select(list, 1));
            Some(0.6)
        }
        4 => {
            let p = pos(v);
            chk("picking a row goes there (5.0 s)", (p - 5.0).abs() < 0.15, &format!("(at {p:.2})"));
            let (_, text, _) = v.t_subed_ids().unwrap();
            let t = if let crate::ui::Kind::TextBox(tb) = &c.ui.n(text).kind { tb.text.clone() } else { String::new() };
            chk("the line's box has both its lines", t == "Вторая строка\nи ещё одна", &format!("({t:?})"));
            // (review fix, 9 Dec) Ctrl+Z in the box never brings the line before's words into this one
            let undo = if let crate::ui::Kind::TextBox(tb) = &c.ui.n(text).kind { tb.undo_len() } else { 99 };
            chk("the box has nothing to undo from the line before", undo == 0, &format!("({undo} steps)"));
            // (review fix, 9 Dec) Make captions while the editor is open: told to close it (its copy of the lines
            // would be written over the new ones)
            v.t_cap_make(c);
            let toast = c.ui.t_toast_text().unwrap_or_default();
            chk("Make captions waits for the editor to close", !v.t_cap_running() && toast == "Close the subtitle editor first", &format!("({toast}, running {})", v.t_cap_running()));
            // typing at the end of it: a third line, through the real keys
            if let crate::ui::Kind::TextBox(tb) = &mut c.ui.nm(text).kind {
                tb.caret = tb.text.len();
                tb.anchor = tb.caret;
            }
            typed(c, text, "\nНовая!");
            Some(0.4)
        }
        5 => {
            let cues = texts(v);
            chk("typed: Enter made a new line, shown in the list", cues.get(1).is_some_and(|c| c.2 == "Вторая строка\nи ещё одна\nНовая!"), &format!("{cues:?}"));
            v.t_jump(c, 6.0);
            Some(0.4)
        }
        6 => {
            let (o, _, _, _) = v.t_subs(c.ui);
            chk("the change shows over the video at once", o == "Вторая строка\nи ещё одна\nНовая!", &format!("({o:?})"));
            let s = v.t_subed(c.ui).unwrap();
            chk("\"changed\", Save on", s.2.ends_with("changed") && s.4 && s.3 == "Save", &format!("{s:?}"));
            // Esc leaves the box (the pane stays)
            v.t_subed_key(c, VK_ESCAPE.0, false, false);
            chk("Esc leaves the box, the pane stays", c.ui.focus.is_none() && v.t_subed(c.ui).is_some(), "");
            click(v, c, "+", 0);
            Some(0.2)
        }
        7 => {
            let cues = texts(v);
            chk("Start +: 5.0 -> 5.1", cues.get(1).is_some_and(|c| (c.0 - 5.1).abs() < 0.001), &format!("{cues:?}"));
            click(v, c, "\u{2212}", 1); // End -
            Some(0.2)
        }
        8 => {
            let cues = texts(v);
            chk("End -: 7.5 -> 7.4", cues.get(1).is_some_and(|c| (c.1 - 7.4).abs() < 0.001), &format!("{cues:?}"));
            v.t_jump(c, 5.5);
            Some(0.4)
        }
        9 => {
            click(v, c, "Now", 0);
            let cues = texts(v);
            chk("Start Now: 5.5", cues.get(1).is_some_and(|c| (c.0 - 5.5).abs() < 0.06), &format!("(at {:.2}) {cues:?}", pos(v)));
            click(v, c, "+1", 0);
            let cues = texts(v);
            let s = v.t_subed(c.ui).unwrap();
            chk("Shift all +1: every line 1 s later, the total shown", cues.first().is_some_and(|c| (c.0 - 2.0).abs() < 0.001) && cues.get(2).is_some_and(|c| (c.0 - 11.0).abs() < 0.001) && s.2.contains("shifted +1.0 s"), &format!("{cues:?} {:?}", s.2));
            click(v, c, "Undo (Ctrl+Z)", 0);
            let cues = texts(v);
            chk("Undo: the shift taken back", cues.first().is_some_and(|c| (c.0 - 1.0).abs() < 0.001), &format!("{cues:?}"));
            // Ctrl+Z (not typing): the Now taken back too
            v.t_subed_key(c, VK_Z.0, false, true);
            let cues = texts(v);
            chk("Ctrl+Z: Now taken back (5.1)", cues.get(1).is_some_and(|c| (c.0 - 5.1).abs() < 0.001), &format!("{cues:?}"));
            v.t_jump(c, 8.5);
            Some(0.4)
        }
        10 => {
            click(v, c, "Add line here", 0);
            let cues = texts(v);
            let (_, text, _) = v.t_subed_ids().unwrap();
            chk("Add line here: a 4th line at 8.5, its box has the focus", cues.len() == 4 && cues.get(2).is_some_and(|c| (c.0 - 8.5).abs() < 0.06 && c.2.is_empty()) && c.ui.focus == Some(text), &format!("{cues:?} focus {:?}", c.ui.focus));
            typed(c, text, "Четвёртая");
            Some(0.3)
        }
        11 => {
            let cues = texts(v);
            chk("its text typed", cues.get(2).is_some_and(|c| c.2 == "Четвёртая"), &format!("{cues:?}"));
            v.t_subed_key(c, VK_ESCAPE.0, false, false);
            click(v, c, "Merge with the next line", 0);
            let cues = texts(v);
            chk("Merge with next: 3 lines, joined, the later end", cues.len() == 3 && cues.get(2).is_some_and(|c| c.2.starts_with("Четвёртая") && c.2.contains("This is a very long") && (c.1 - 12.0).abs() < 0.001), &format!("{cues:?}"));
            // Delete on the list (never the video)
            let (list, _, _) = v.t_subed_ids().unwrap();
            c.ui.set_focus(Some(list));
            let name = v.t_cur_name();
            v.t_subed_key(c, VK_DELETE.0, false, false);
            let cues = texts(v);
            chk("Delete on the list: the line, not the video", cues.len() == 2 && v.t_cur_name() == name, &format!("{cues:?}"));
            // next / previous are off
            v.t_do(c, "next");
            Some(0.8)
        }
        12 => {
            chk("next file is off while it is open", v.t_cur_name() == "a_clip.mp4", &v.t_cur_name());
            v.t_subed_key(c, VK_ESCAPE.0, false, false);
            Some(0.4)
        }
        13 => {
            chk("Esc again closes the pane", v.t_subed(c.ui).is_none(), "");
            let card = v.t_card_text(c);
            chk("the card: not saved yet, with Save as...", card.contains("aren't saved yet") && v.t_card_buttons(c.ui).contains("Save as..."), &format!("({card:?} {})", v.t_card_buttons(c.ui)));
            if c.ui.layout_dirty {
                c.ui.layout();
            }
            let st = v.t_stage_rect(c.ui);
            chk("the picture back to the whole width", st.r() >= c.ui.w - 1.0, &format!("{st:?}"));
            v.t_do(c, "editSubs");
            Some(0.6)
        }
        14 => {
            let s = v.t_subed(c.ui);
            chk("reopened: the 2 edited lines, still changed", s.as_ref().is_some_and(|s| s.0 == 2 && s.2.contains("changed") && s.4), &format!("{s:?}"));
            click(v, c, "Save", 0);
            let s = v.t_subed(c.ui).unwrap();
            chk("Save asks once more", s.3 == "Replace the file?", &s.3);
            click(v, c, "Replace the file?", 0);
            Some(0.4)
        }
        15 => {
            let s = v.t_subed(c.ui).unwrap();
            let back = fvcaptions::subs::load(&dir.join("a_clip.srt")).map(|l| l.cues.iter().map(|c| c.text.clone()).collect::<Vec<_>>()).unwrap_or_default();
            chk("Save wrote a_clip.srt (read back)", back.len() == 2 && back[0] == "Привет, мир" && back[1] == "Вторая строка\nи ещё одна\nНовая!", &format!("{back:?}"));
            chk("saved: not changed, Save off", !s.2.contains("changed") && !s.4 && s.3 == "Save", &format!("{s:?}"));
            chk("no temporary file left", !dir.join("a_clip.srt.fvsubs.tmp").exists(), "");
            click(v, c, "Save as...", 0);
            Some(0.4)
        }
        16 => {
            let p = std::path::Path::new(&save_to).join("a_clip (edited).srt");
            chk("Save as: \"a_clip (edited).srt\" (a_clip.srt is there)", p.exists(), &p.display().to_string());
            let s = v.t_subed(c.ui).unwrap();
            chk("the pane now names it", s.2.starts_with("a_clip (edited).srt"), &s.2);
            v.t_do(c, "editSubs"); // the key again closes it
            Some(0.3)
        }
        17 => {
            chk("Ctrl+E again closes it, no card (all saved)", v.t_subed(c.ui).is_none() && !v.t_card_text(c).contains("aren't saved"), &v.t_card_text(c));
            v.t_step(c, 1);
            Some(1.5)
        }
        18 => {
            chk("c_clip: no subtitles", v.t_cur_name() == "c_clip.mp4" && v.t_subs_count() == 0, &v.t_cur_name());
            let menu = v.t_subs_menu_labels();
            chk("the menu says Write subtitles...", menu.iter().any(|l| l == "Write subtitles...") && !menu.iter().any(|l| l.starts_with("Save a copy with subtitles")), &format!("{menu:?}"));
            v.t_do(c, "editSubs");
            Some(0.6)
        }
        19 => {
            let s = v.t_subed(c.ui);
            chk("Write: New subtitles, 0 lines, Save on", s.as_ref().is_some_and(|s| s.0 == 0 && s.2.starts_with("New subtitles") && s.4), &format!("{s:?}"));
            v.t_jump(c, 1.0);
            Some(0.4)
        }
        20 => {
            click(v, c, "Add line here", 0);
            let (_, text, _) = v.t_subed_ids().unwrap();
            typed(c, text, "Hello");
            Some(0.3)
        }
        21 => {
            v.t_subed_key(c, VK_ESCAPE.0, false, false);
            click(v, c, "Save", 0);
            Some(0.4)
        }
        22 => {
            let p = std::path::Path::new(&save_to).join("c_clip.srt");
            let back = fvcaptions::subs::load(&p).map(|l| l.cues.iter().map(|c| (c.from, c.text.clone())).collect::<Vec<_>>()).unwrap_or_default();
            chk("Save on new subtitles = Save as: c_clip.srt with the line", back.len() == 1 && back[0].1 == "Hello" && (back[0].0 - 1.0).abs() < 0.06, &format!("{back:?}"));
            v.t_jump(c, 1.5);
            Some(0.3)
        }
        23 => {
            let (o, _, _, _) = v.t_subs(c.ui);
            chk("and it shows on the video", o == "Hello", &format!("({o:?})"));
            crate::vtest::shot(c, "subedit_write");
            Some(0.3)
        }
        24 => {
            let bad = BAD.load(Ordering::Relaxed);
            util::log(&format!("test subedit: {}", if bad == 0 { "all ok".to_string() } else { format!("{bad} FAILED") }));
            util::log("test subedit end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
        _ => Some(1.0),
    }
}
