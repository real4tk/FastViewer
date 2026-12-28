// `--test trimwidths` (round 3, 6 Dec 2026), hidden: the trim bar at window widths from wide to really narrow, in the
// look (run3's -Look), a picture of each (`--out`):
//   at a narrower window the trim bar's buttons lost their words and became icons only. Keep the words: shorten them
//    instead ("Replace", "GIF", "Discord"), and only drop words at a really narrow width. Replace original must always
//    keep a word, because it changes the file.
// Checked at each width: every shown button inside the bar and none over another; Replace and Save always have a word;
// the small buttons keep theirs while the bar has room for them; a GIF that doesn't fit is in the More menu.
// Round 5: Send to Discord is always in the More menu (no button); GIF has its word or its icon, never both.
use crate::ui::Kind;
use crate::util;
use crate::viewer::Viewer;
use crate::window::{Act, Ctx};
use std::cell::RefCell;

const WIDTHS: [i32; 9] = [1200, 1000, 880, 780, 700, 620, 540, 460, 400];

#[derive(Default)]
struct St {
    ph: usize,
    bad: u32,
    resize: Option<i32>,
}
thread_local! {
    static S: RefCell<St> = RefCell::new(St::default());
}
fn log(s: &str) {
    util::log(&format!("test trimwidths: {s}"));
}
fn chk(what: &str, ok: bool, d: &str) {
    if !ok {
        S.with(|s| s.borrow_mut().bad += 1);
    }
    log(&format!("{what}: {} {d}", if ok { "ok" } else { "FAILED" }));
}
fn set_size(c: &mut Ctx, w: i32, h: i32) {
    c.acts.push(Act::Call(Box::new(move |hw| unsafe {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let _ = SetWindowPos(hw, None, 0, 0, w, h, SWP_NOMOVE | SWP_NOZORDER | SWP_NOACTIVATE);
    })));
}

pub fn script(v: &mut Viewer, c: &mut Ctx, step: u32) -> Option<f64> {
    if step == 1 {
        log("start");
        return Some(1.0);
    }
    let ph = S.with(|s| s.borrow().ph);
    if ph == 0 {
        if v.t_video_ready().is_none() {
            return Some(0.2);
        }
        if v.t_trim().is_none() {
            v.t_do(c, "trim");
            return Some(1.0);
        }
        // a selection in the middle: both handles away from the ends (their look in the pictures)
        let d = v.t_video_ready().unwrap_or(10.0);
        v.t_trim_set(c, d * 0.2, d * 0.7);
        set_size(c, WIDTHS[0], 700);
        S.with(|s| s.borrow_mut().ph = 1);
        return Some(1.0);
    }
    if let Some(w) = S.with(|s| s.borrow_mut().resize.take()) {
        set_size(c, w, 700);
        return Some(1.2);
    }
    let i = ph - 1;
    if i >= WIDTHS.len() {
        let bad = S.with(|s| s.borrow().bad);
        log(&format!("end: {}", if bad == 0 { "all ok".to_string() } else { format!("{bad} FAILED") }));
        util::log("test trimwidths end");
        c.acts.push(Act::Close);
        return Some(30.0);
    }
    let Some(ids) = v.t_trim_ids() else { return Some(0.3) };
    let get = |n: &str| ids.iter().find(|x| x.0 == n).map(|x| x.1).unwrap();
    let bar = c.ui.n(get("bar")).rect;
    let label = |c: &Ctx, n: &str| match &c.ui.n(get(n)).kind {
        Kind::Button { label, .. } => label.clone(),
        _ => String::new(),
    };
    let names = ["sound", "gif", "cancel", "replace", "save", "more"];
    let mut row = vec![];
    for n in names {
        let id = get(n);
        if c.ui.n(id).shown {
            row.push((n, c.ui.n(id).rect, label(c, n)));
        }
    }
    let said: Vec<String> = row.iter().map(|(n, r, l)| format!("{n}[{l}] {:.0}..{:.0}", r.x, r.r())).collect();
    log(&format!("window {} (bar {:.0} DIPs, {:.0}..{:.0}): {}", WIDTHS[i], bar.w, bar.x, bar.r(), said.join(", ")));
    let inside = row.iter().all(|(_, r, _)| r.x >= bar.x + 13.0 && r.r() <= bar.r() - 13.0);
    chk(&format!("{}: every button inside the bar", WIDTHS[i]), inside, "");
    let apart = row.windows(2).all(|p| p[0].1.r() <= p[1].1.x + 0.5);
    chk(&format!("{}: no button over another", WIDTHS[i]), apart, "");
    chk(&format!("{}: Replace has a word", WIDTHS[i]), label(c, "replace").starts_with("Replace"), &format!("({})", label(c, "replace")));
    chk(&format!("{}: Save has a word", WIDTHS[i]), label(c, "save").starts_with("Save"), &format!("({})", label(c, "save")));
    if bar.w >= 780.0 {
        let words = ["gif", "cancel"].iter().all(|n| !label(c, n).is_empty());
        chk(&format!("{}: the small buttons keep their words (room enough)", WIDTHS[i]), words, "");
    }
    if WIDTHS[i] >= 1200 {
        chk("wide: every word whole", label(c, "replace") == "Replace original" && label(c, "save") == "Save clip", "");
    }
    let g = c.ui.n(get("gif")).shown;
    if g {
        let icon = matches!(&c.ui.n(get("gif")).kind, Kind::Button { icon: Some(_), .. });
        chk(&format!("{}: GIF has its word or its icon, not both", WIDTHS[i]), icon == label(c, "gif").is_empty(), &format!("([{}] icon {icon})", label(c, "gif")));
    }
    let labels = v.t_trim_more_labels(c);
    chk(&format!("{}: Send to Discord is in the More menu", WIDTHS[i]), labels.iter().any(|l| l == "Send to Discord"), &format!("({labels:?})"));
    if !g {
        chk(&format!("{}: the hidden GIF is in the More menu", WIDTHS[i]), labels.iter().any(|l| l == "Make GIF"), &format!("({labels:?})"));
    }
    // the picture above the bar (after a resize too: round 3, the pan clamp put it back behind the bar)
    let (above, why) = crate::vtest_trim::fits_above(v, c);
    chk(&format!("{}: the picture above the trim bar", WIDTHS[i]), above, &why);
    crate::vtest::shot(c, &format!("trim_w{}", WIDTHS[i]));
    S.with(|s| s.borrow_mut().ph += 1);
    // (the next size only after the picture is taken: in the same step the picture caught the resize)
    if i + 1 < WIDTHS.len() {
        let w = WIDTHS[i + 1];
        S.with(|s| s.borrow_mut().resize = Some(w));
    }
    Some(0.5)
}
