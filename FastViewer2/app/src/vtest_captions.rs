// Phase 4c tests: subtitles and captions. Hidden and silent like every `--test`.
//
// `--test subs` (-File subs\a_clip.mp4 -Set "autoplay=0"): the folder has a_clip.mp4 + a_clip.srt (Russian, a
// two-line cue, a long line), b_clip.mp4 + b_clip.vtt, c_clip.mp4 without any. Checks 1.x's behaviour: the lines
// at the player's clock, nothing between cues, the box at most 82% wide and clear of the video bar, S turns them off
// and on, the CC button only for a file with subtitles and lit while they show, the three sizes, .vtt with its <i>
// tags gone, a file without subtitles keeps the setting. `--no-captions` (subtitles never looked for) must fail it.
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::sync::atomic::{AtomicU32, Ordering};

static BAD: AtomicU32 = AtomicU32::new(0);

fn chk(what: &str, ok: bool, detail: &str) {
    if !ok {
        BAD.fetch_add(1, Ordering::Relaxed);
    }
    util::log(&format!("test subs: {what}: {}{}", if ok { "ok" } else { "FAILED" }, if detail.is_empty() { String::new() } else { format!(" {detail}") }));
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    let shown = |v: &Viewer, c: &Ctx| {
        let (o, e, size, r) = v.t_subs(c.ui);
        (o, e, size, r)
    };
    match step {
        1 => {
            BAD.store(0, Ordering::Relaxed);
            if v.t_player().is_none() {
                return None;
            }
            Some(1.0)
        }
        2 => {
            chk("a_clip.srt found (3 lines)", v.t_subs_count() == 3, &format!("(got {})", v.t_subs_count()));
            v.t_bars(c.ui, false);
            v.t_jump(c, 1.5);
            crate::vtest::shot(c, "subs_line");
            Some(0.5)
        }
        3 => {
            let (o, _, size, r) = shown(v, c);
            chk("at 1.5 s: \"Привет, мир\"", o == "Привет, мир" && r.is_some(), &format!("(got {o:?}, {r:?})"));
            let want = (0.035 * c.ui.h).clamp(12.0, 56.0).round();
            chk("medium size: 3.5% of the window's height", (size - want).abs() < 1.0, &format!("(got {size}, want {want})"));
            if let Some(r) = r {
                let mid = r.x + r.w / 2.0;
                chk("centred", (mid - c.ui.w / 2.0).abs() < 2.0, &format!("(middle {mid:.1} of {:.1})", c.ui.w));
                chk("near the bottom with the bars hidden", r.y + r.h > c.ui.h * 0.85 && r.y + r.h <= c.ui.h, &format!("(bottom {:.1} of {:.1})", r.y + r.h, c.ui.h));
            }
            v.t_jump(c, 4.0);
            Some(0.5)
        }
        4 => {
            let (o, _, _, r) = shown(v, c);
            chk("at 4 s (between lines): nothing", o.is_empty() && r.is_none(), &format!("(got {o:?})"));
            v.t_jump(c, 6.0);
            Some(0.5)
        }
        5 => {
            let (o, _, _, r) = shown(v, c);
            chk("at 6 s: both lines of the second cue", o == "Вторая строка\nи ещё одна" && r.is_some(), &format!("(got {o:?})"));
            v.t_bars(c.ui, true);
            crate::vtest::shot(c, "subs_bar");
            Some(0.6)
        }
        6 => {
            if c.ui.layout_dirty {
                c.ui.layout();
            }
            let (_, _, _, r) = shown(v, c);
            let bar = v.t_seek_rect(c.ui);
            match (r, bar) {
                (Some(r), Some(b)) => chk("clear of the video bar while it shows", r.y + r.h <= b.y, &format!("(subtitles end {:.1}, time bar starts {:.1})", r.y + r.h, b.y)),
                _ => chk("subtitles and time bar shown", false, &format!("({r:?}, {bar:?})")),
            }
            let btn = v.t_subs_btn(c.ui);
            chk("CC button shown and lit", btn == Some((true, true)), &format!("(got {btn:?})"));
            v.t_jump(c, 11.0);
            Some(0.5)
        }
        7 => {
            let (o, _, _, r) = shown(v, c);
            let wide = r.map(|r| r.w).unwrap_or(0.0);
            chk("the long line wraps, at most 82% wide", o.starts_with("This is a very long") && wide > 0.0 && wide <= c.ui.w * 0.82 + 1.0 && r.is_some_and(|r| r.h > 0.035 * c.ui.h * 2.0), &format!("(w {wide:.1} of {:.1}, {r:?}, {o:?})", c.ui.w));
            v.t_do(c, "subtitles");
            Some(0.4)
        }
        8 => {
            let (_, _, _, r) = shown(v, c);
            chk("S: subtitles off, nothing shown", r.is_none() && !v.t_subs_on(), "");
            let btn = v.t_subs_btn(c.ui);
            chk("CC button still there, not lit", btn == Some((true, false)), &format!("(got {btn:?})"));
            v.t_do(c, "subtitles");
            v.t_set_sub_size(c, 2);
            v.t_jump(c, 1.5);
            Some(0.5)
        }
        9 => {
            let (o, _, size, r) = shown(v, c);
            let want = (0.046 * c.ui.h).clamp(12.0, 56.0).round();
            chk("S again: on; large = 4.6%", o == "Привет, мир" && r.is_some() && (size - want).abs() < 1.0, &format!("(got {o:?}, {size} want {want})"));
            v.t_set_sub_size(c, 0);
            Some(0.3)
        }
        10 => {
            let (_, _, size, _) = shown(v, c);
            let want = (0.027 * c.ui.h).clamp(12.0, 56.0).round();
            chk("small = 2.7%", (size - want).abs() < 1.0, &format!("(got {size} want {want})"));
            v.t_set_sub_size(c, 1);
            v.t_step(c, 1);
            Some(1.5)
        }
        11 => {
            chk("b_clip.vtt found (2 lines)", v.t_subs_count() == 2, &format!("(got {}, file {:?})", v.t_subs_count(), v.t_cur_name()));
            v.t_jump(c, 4.5);
            Some(0.5)
        }
        12 => {
            let (o, _, _, _) = shown(v, c);
            chk(".vtt line, its <i> tag gone", o == "Tweede regel", &format!("(got {o:?}; {})", v.t_subs_why()));
            v.t_step(c, 1);
            Some(1.5)
        }
        13 => {
            let (_, _, _, r) = shown(v, c);
            chk("c_clip: no subtitles, nothing shown", v.t_subs_count() == 0 && r.is_none(), &format!("(got {})", v.t_subs_count()));
            let btn = v.t_subs_btn(c.ui);
            chk("no CC button", btn.is_none_or(|b| !b.0), &format!("(got {btn:?})"));
            v.t_do(c, "subtitles");
            chk("S on a file without subtitles keeps the setting (1.x)", v.t_subs_on(), "");
            v.t_step(c, -2);
            Some(1.5)
        }
        14 => {
            v.t_jump(c, 1.5);
            Some(0.5)
        }
        15 => {
            let (o, _, _, _) = shown(v, c);
            chk("back to a_clip: its lines again", o == "Привет, мир", &format!("(got {o:?}; {})", v.t_subs_why()));
            let b = BAD.load(Ordering::Relaxed);
            util::log(&format!("test subs: {b} things wrong"));
            util::log("test subs end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
        _ => Some(1.0),
    }
}

/// `--test subsbench` (-File subs\a_clip.mp4): how long a subtitle line takes to appear and how much an unchanged one
/// costs per frame. Compared between builds (tests\subsbench.ps1); nothing here passes or fails.
pub fn bench(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    match step {
        1 => if v.t_player().is_none() { None } else { Some(1.0) },
        2..=7 => {
            let ru = ["Привет, как у тебя дела сегодня", "Оборудование, что есть на флоте,", "является самым современным", "Он смотрел на неё и молчал", "Мы пойдём туда завтра утром", "Кто-нибудь видел мою книгу"];
            let en = ["Hello, how are you doing today", "The equipment the fleet has", "is the most modern there is", "He looked at her in silence", "We'll go there tomorrow morning", "Has anyone seen my book"];
            let texts: Vec<(String, Option<String>)> = (0..400).map(|i| {
                let k = i + 1000 * step as usize; // (never the same text twice: no layout from the cache)
                (format!("{} {k},\n{}.", ru[i % 6], ru[(i + 1 + i / 6) % 6]), (i % 2 == 0).then(|| format!("{} {k}, {}.", en[i % 6], en[(i + 1 + i / 6) % 6])))
            }).collect();
            let (mut d, mut a, same) = v.t_subs_bench(c, &texts);
            d.sort_by(|x, y| x.partial_cmp(y).unwrap());
            a.sort_by(|x, y| x.partial_cmp(y).unwrap());
            util::log(&format!("test subsbench: round {}: new line {:.1} us (95%: {:.1}), with its frame {:.1} us (95%: {:.1}), unchanged {same:.0} ns", step - 1, d[200], d[380], a[200], a[380]));
            Some(0.4)
        }
        8 => {
            util::log("test subsbench end");
            c.acts.push(Act::Close);
            Some(10.0)
        }
        _ => Some(1.0),
    }
}
