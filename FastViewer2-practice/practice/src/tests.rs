use crate::card::{self, Card, Prompt};
use crate::fsrs::{self, Memory};
use crate::progress::{Ask, Grade, How, KNOWN_DAYS, Progress};
use crate::session::{self, Pick, Session};
use crate::words::{self, SavedWord, key, plain};
use crate::{Clock, DAY, moved};
use Grade::*;

fn at_day(d: i64) -> Clock {
    Clock { now: d * DAY + 12 * 3600, utc_offset: 0 }
}
fn scratch(name: &str) -> std::path::PathBuf {
    let d = std::env::temp_dir().join(format!("fvpractice-test-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}
fn word(word: &str, lemma: &str, shown: &str, meaning: &str, line: &str) -> SavedWord {
    SavedWord { word: word.into(), lemma: lemma.into(), shown: shown.into(), lang: "ru".into(), kind: "verb, imperfective".into(), meaning: meaning.into(), line: line.into(), ..Default::default() }
}
fn many(n: usize) -> Vec<SavedWord> {
    let abc: Vec<char> = "абвгдежзиклмнопрстуфхцчшэюя".chars().collect();
    (0..n).map(|i| {
        let l: String = [abc[i % 27], abc[i / 27 % 27], 'т', 'ь'].iter().collect();
        SavedWord { added: format!("2026-12-01 00:00:{:02}", i), ..word(&l, &l, &l, &format!("m{i}"), &format!("Я хочу {l} это.")) }
    }).collect()
}

// ---- FSRS-6 against py-fsrs's own tests (tests/test_basic.py)

#[test]
fn fsrs_intervals_as_py_fsrs() {
    // test_review_card: each review on its due time, no fuzz
    let grades = [Knew, Knew, Knew, Knew, Knew, Knew, Missed, Missed, Knew, Knew, Knew, Knew, Knew];
    let mut m = None;
    let (mut days, mut out) = (0, Vec::new());
    // py-fsrs has learning steps of minutes: the first Good and the two misses wait minutes (0 days), as does the
    // first Good after the misses' one relearning step -> its due is 0 / 0 / 0 days, the rest is the interval
    let steps_zero = [0usize, 6, 7];
    for (i, g) in grades.iter().enumerate() {
        let n = fsrs::step(m, days, *g);
        m = Some(n);
        days = if steps_zero.contains(&i) { 0 } else { fsrs::interval(n, 36500) };
        out.push(days);
    }
    assert_eq!(out, [0, 2, 11, 46, 163, 498, 0, 0, 2, 4, 7, 12, 21]);
}

#[test]
fn fsrs_memory_as_py_fsrs() {
    // test_memo_state
    let mut m: Option<Memory> = None;
    for (g, d) in [Missed, Knew, Knew, Knew, Knew, Knew].iter().zip([0, 0, 1, 3, 8, 21]) {
        m = Some(fsrs::step(m, d, *g));
    }
    let m = m.unwrap();
    assert!((m.stability - 53.62691).abs() < 1e-4, "{m:?}");
    assert!((m.difficulty - 6.3574867).abs() < 1e-4, "{m:?}");
}

#[test]
fn spread_stays_in_py_fsrs_ranges() {
    for (d, lo, hi) in [(1, 1, 1), (2, 2, 2), (3, 2, 4), (10, 8, 12), (30, 27, 33), (100, 93, 107)] {
        let all: Vec<i64> = (0..1000).map(|u| fsrs::spread(d, u as f64 / 1000.0, 36500)).collect();
        assert_eq!((*all.iter().min().unwrap(), *all.iter().max().unwrap()), (lo, hi), "{d}");
    }
}

#[test]
fn known_later_missed_sooner() {
    let good = fsrs::step(None, 0, Knew);
    let bad = fsrs::step(None, 0, Missed);
    assert!(fsrs::interval(good, 365) > fsrs::interval(bad, 365));
    let g2 = fsrs::step(Some(good), 2, Knew);
    let b2 = fsrs::step(Some(good), 2, Missed);
    assert!(g2.stability > good.stability && b2.stability < good.stability);
    let mut m = good;
    for _ in 0..12 {
        m = fsrs::step(Some(m), fsrs::interval(m, 365), Knew);
    }
    assert_eq!(fsrs::interval(m, 365), 365);
}

// ---- cards

#[test]
fn the_word_is_blanked_and_nothing_else() {
    let c = Card::new(&word("са́мым", "самый", "са́мый", "the most", "Оборудование, что есть на флоте,\nявляется самым современным.")).unwrap();
    assert_eq!(c.prompt, Prompt::Line("Оборудование, что есть на флоте, является _____ современным.".into()));
    assert_eq!((c.word.as_str(), c.base.as_deref()), ("са́мым", Some("са́мый")));
    let u: Vec<u16> = c.line.encode_utf16().collect();
    let (s, n) = c.marks[0];
    assert_eq!(String::from_utf16_lossy(&u[s as usize..(s + n) as usize]), "самым");
}

#[test]
fn blank_cases() {
    let q = |w: SavedWord| match Card::new(&w).unwrap().prompt {
        Prompt::Line(l) | Prompt::Meaning(l) => l,
    };
    // every time the same form stands there; not inside longer words
    assert_eq!(q(word("он", "он", "он", "he", "Он знает, что он вон там.")), "_____ знает, что _____ вон там.");
    // ё / е, capitals, hyphens
    assert_eq!(q(word("ещё", "ещё", "ещё", "more", "Еще кофе?")), "_____ кофе?");
    assert_eq!(q(word("что-то", "что-то", "что́-то", "something", "- Что-то не так.\n- Что?")), "- _____ не так.\n- Что?");
    // tags out
    assert_eq!(q(word("да", "да", "да", "yes", "{\\an8}<i>Да, сэр.</i>")), "_____, сэр.");
    // the saved form is not there, another form is
    let mut w = word("", "идти", "идти́", "to go", "Мы идём домой.");
    w.forms = vec!["идти".into(), "идем".into()];
    assert_eq!(q(w), "Мы _____ домой.");
    // no line: the meaning
    assert_eq!(Card::new(&word("дом", "дом", "дом", "house", "")).unwrap().prompt, Prompt::Meaning("house".into()));
    assert!(Card::new(&word("дом", "дом", "дом", "", "Нет.")).is_none());
}

#[test]
fn a_line_start_capital_is_not_the_word() {
    let c = Card::new(&word("Смотрю́", "смотреть", "смотре́ть", "to look", "Смотрю телевизор.")).unwrap();
    assert_eq!(c.word, "смотрю́");
}

#[test]
fn both_languages_in_one_line() {
    let w = word("да", "да", "да", "yes", "Да, 5 минут.\nYes, 5 minutes.");
    let c = Card::new(&w).unwrap();
    assert_eq!(c.prompt, Prompt::Line("_____, 5 минут.".into()));
    assert_eq!(c.line_tr, "Yes, 5 minutes.");
}

#[test]
fn four_different_choices_one_right() {
    let mut all = many(3);
    let mut w = word("смотре́л", "смотреть", "смотре́ть", "to look, to watch", "Он работал и смотрел.");
    w.forms = vec!["смотрю".into(), "смотрела".into()];
    all.push(w.clone());
    all.push(word("гляде́л", "глядеть", "гляде́ть", "to look", ""));
    all.push(word("смотрела", "смотреть", "смотре́ть", "x", ""));
    let c = Card::new(&w).unwrap();
    let mut places = [0; 4];
    for seed in 0..400 {
        let (ch, r) = c.choices(&w, &all, seed);
        assert_eq!(ch.len(), 4);
        assert_eq!(ch[r], "смотрел");
        places[r] += 1;
        let mut k: Vec<String> = ch.iter().map(|x| key(x)).collect();
        k.sort();
        k.dedup();
        assert_eq!(k.len(), 4, "{ch:?}");
        // not another word of the line, one meaning the same, or a form of the word
        assert!(!ch.iter().any(|x| ["работал", "глядел", "смотрела"].contains(&x.as_str())), "{ch:?}");
    }
    assert!(places.iter().all(|p| *p > 50), "{places:?}");
}

#[test]
fn common_words_are_sound() {
    for (f, l, p) in crate::common::WORDS {
        assert!(!f.is_empty() && !l.is_empty() && *f == f.to_lowercase() && f.chars().all(|c| ('а'..='я').contains(&c) || c == 'ё'), "{f}");
        assert!(["verb", "noun", "adjective", "adverb", "conjunction", "preposition", "pronoun"].contains(p));
    }
}

#[test]
fn scenes() {
    assert_eq!(card::scene(100.0, Some(103.0), "x"), (98.5, 103.6));
    assert_eq!(card::scene(0.5, Some(2.0), "x"), (0.0, 2.6));
    let (a, b) = card::scene(100.0, None, "Оборудование, что есть на флоте, является самым современным.");
    assert!(a == 98.5 && b > 104.0 && b < 108.0);
    assert!(card::scene(100.0, Some(129.0), "x").1 <= 112.5);
}

// ---- reading

#[test]
fn reads_what_1_34_writes() {
    let t = "\u{feff}{\"word\":\"смотре́л\",\"lemma\":\"смотреть\",\"shown\":\"смотре́ть\",\"lang\":\"ru\",\"kind\":\"verb\",\"meaning\":\"to look\",\"meaningLang\":\"en\",\"line\":\"Он\\nсмотрел \\u0027туда\\u0027.\",\"lineTr\":null,\"file\":\"C:\\\\a b\\\\x.mp4\",\"at\":12.345,\"added\":\"2026-12-20 22:00:00\",\"forms\":[\"смотрю\"]}\n\
             this line is broken\n{\"lemma\":\"\"}\n\n{\"word\":\"dog\",\"lemma\":\"dog\",\"lang\":\"en\"}\n{\"word\":\"да\",\"lemma\":\"да\",\"lang\":\"ru\",\"at\":\"7.5\",\"added\":\"2026-12-19 10:00:00\"}\n{\"cut";
    let w = words::from_text(t, "ru");
    assert_eq!(w.iter().map(|w| w.lemma.as_str()).collect::<Vec<_>>(), ["да", "смотреть"]);
    assert_eq!((w[0].at, w[1].at), (7.5, 12.345));
    assert_eq!(w[1].line, "Он\nсмотрел 'туда'.");
    assert_eq!(w[1].file, "C:\\a b\\x.mp4");
    assert_eq!(plain("е\u{308}лка́"), "ёлка");
    assert!(words::read(std::path::Path::new("Z:\\no\\such.jsonl"), "ru").unwrap().is_empty());
}

// ---- progress

#[test]
fn progress_survives_and_words_stay_untouched() {
    let d = scratch("progress");
    let (wf, pf) = (d.join("words.jsonl"), d.join("sub").join("practice.jsonl"));
    std::fs::write(&wf, "{\"word\":\"да\",\"lemma\":\"да\",\"lang\":\"ru\",\"meaning\":\"yes\"}\r\n").unwrap();
    let before = (std::fs::read(&wf).unwrap(), std::fs::metadata(&wf).unwrap().modified().unwrap());
    let ws = words::read(&wf, "ru").unwrap();
    let mut p = Progress::open(&pf).unwrap();
    assert!(!pf.exists(), "no file before the first answer");
    let mut s = Session::plan(&ws, &p, at_day(100), Pick::Due, 10);
    s.answer(&mut p, Knew, How::Thought, at_day(100)).unwrap();
    assert_eq!(before, (std::fs::read(&wf).unwrap(), std::fs::metadata(&wf).unwrap().modified().unwrap()));
    let q = Progress::open(&pf).unwrap();
    let st = *q.state("ru:да").unwrap();
    assert_eq!((st.due, st.answers, st.missed), (102, 1, 0));
    // a second window's answer is taken in; a line cut off by a power cut costs only itself
    let mut b = Progress::open(&pf).unwrap();
    b.answer("ru:да", Ask::Meaning, Missed, How::Picked, at_day(102)).1.unwrap();
    use std::io::Write;
    std::fs::OpenOptions::new().append(true).open(&pf).unwrap().write_all(b"{\"word\":\"ru:\xd0").unwrap();
    p.answer("ru:дом", Ask::Meaning, Knew, How::Thought, at_day(102)).1.unwrap();
    let r = Progress::open(&pf).unwrap();
    assert_eq!(r.state("ru:да").unwrap().missed, 1);
    assert_eq!(r.state("ru:дом").unwrap().answers, 1);
    assert_eq!(p.state("ru:да").unwrap().missed, 1);
    // picking from four stays on
    assert!(!r.pick());
    p.set_pick(true).unwrap();
    assert!(Progress::open(&pf).unwrap().pick());
    p.set_pick(false).unwrap();
    let r = Progress::open(&pf).unwrap();
    assert!(!r.pick() && r.state("ru:дом").is_some());
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn a_file_that_cannot_be_written_is_told() {
    let d = scratch("nowrite");
    std::fs::create_dir_all(d.join("practice.jsonl")).unwrap(); // a folder where the file should be
    assert!(Progress::open(&d.join("practice.jsonl")).is_err());
    let mut p = Progress::open(&d.join("x").join("p.jsonl")).unwrap();
    std::fs::write(d.join("x"), "a file where the folder should be").unwrap();
    let (s, r) = p.answer("ru:да", Ask::Meaning, Knew, How::Thought, at_day(1));
    assert!(r.is_err() && s.answers == 1 && p.state("ru:да").is_some());
    let _ = p.refresh();
    assert!(p.state("ru:да").is_some(), "an unsaved answer still counts in this session");
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn a_day_starts_at_four() {
    let c = |h: i64| Clock { now: 1000 * DAY + h * 3600, utc_offset: 3600 };
    assert_eq!(c(22).day(), c(26).day()); // 23:00 and 03:00
    assert_eq!(c(22).day() + 1, c(27).day()); // 04:00
}

#[test]
fn the_time_zone_from_the_local_time() {
    // 2026-12-21 21:30:40 UTC, 22:30 in Amsterdam; and a zone behind UTC, over a new year
    assert_eq!(Clock::local(1797888640, 2026, 12, 21, 22, 30).utc_offset, 3600);
    assert_eq!(Clock::local(1798765200, 2026, 12, 31, 20, 0).utc_offset, -5 * 3600);
}

// ---- sessions

#[test]
fn a_session_is_ten_and_missed_words_return_in_it() {
    let d = scratch("session");
    let mut p = Progress::open(&d.join("p.jsonl")).unwrap();
    let ws = many(30);
    let mut s = Session::plan(&ws, &p, at_day(50), Pick::Due, session::SIZE);
    assert_eq!(s.place(), (0, 10));
    let first = s.card().unwrap().id.clone();
    s.answer(&mut p, Missed, How::Thought, at_day(50)).unwrap();
    let mut seen = Vec::new();
    while s.card().unwrap().id != first {
        seen.push(s.card().unwrap().id.clone());
        s.answer(&mut p, Knew, How::Thought, at_day(50)).unwrap();
    }
    assert_eq!(seen.len(), 3);
    assert!(s.again());
    s.answer(&mut p, Knew, How::Thought, at_day(50)).unwrap();
    while s.card().is_some() {
        s.answer(&mut p, Knew, How::Picked, at_day(50)).unwrap();
    }
    assert_eq!(s.place(), (10, 10));
    let sum = s.summary();
    assert_eq!((sum.len(), sum[0].card.id.clone(), sum[0].missed), (10, first.clone(), 1));
    assert!(sum[0].days < sum[1].days, "the missed word comes back sooner: {} {}", sum[0].days, sum[1].days);
    // the next session asks other words; the missed one is back tomorrow
    let n = Session::plan(&ws, &p, at_day(50), Pick::Due, 10);
    assert!(n.queue.iter().all(|i| !sum.iter().any(|x| x.card.id == i.card.id)));
    assert_eq!(session::waiting(&ws, &p, at_day(50)), 20);
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn a_word_never_known_does_not_hold_the_session() {
    let d = scratch("stubborn");
    let mut p = Progress::open(&d.join("p.jsonl")).unwrap();
    let ws = many(10);
    let mut s = Session::plan(&ws, &p, at_day(1), Pick::Due, 10);
    let mut n = 0;
    while s.card().is_some() {
        s.answer(&mut p, Missed, How::Thought, at_day(1)).unwrap();
        n += 1;
    }
    assert_eq!(n, 30);
    assert!(s.summary().iter().all(|x| x.days == 0));
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn stopping_keeps_everything() {
    let d = scratch("stop");
    let f = d.join("p.jsonl");
    let mut p = Progress::open(&f).unwrap();
    let ws = many(12);
    let mut s = Session::plan(&ws, &p, at_day(1), Pick::Due, 10);
    s.answer(&mut p, Knew, How::Thought, at_day(1)).unwrap();
    s.answer(&mut p, Missed, How::Thought, at_day(1)).unwrap();
    let sum = s.summary();
    assert_eq!((sum.len(), sum[0].missed, sum[0].days), (2, 1, 0));
    drop((s, p));
    let p = Progress::open(&f).unwrap();
    assert_eq!(session::waiting(&ws, &p, at_day(1)), 11);
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn an_answer_taken_back_never_was() {
    let d = scratch("undo");
    let f = d.join("p.jsonl");
    let mut p = Progress::open(&f).unwrap();
    let ws = many(4);
    let read = |id: &str| Progress::open(&f).unwrap().state(id).copied();
    // the first answer a word ever got: it is new again
    let mut s = Session::plan(&ws, &p, at_day(1), Pick::Due, 10);
    assert!(s.can_undo().is_none());
    s.undo(&mut p).unwrap();
    let id = s.card().unwrap().id.clone();
    let choices = s.choices();
    s.answer(&mut p, Missed, How::Thought, at_day(1)).unwrap();
    assert_eq!(s.can_undo().unwrap().id, id);
    assert!(read(&id).is_some());
    s.undo(&mut p).unwrap();
    assert_eq!((s.card().unwrap().id.clone(), s.place(), s.again(), s.anything_answered()), (id.clone(), (0, 4), false, false));
    assert!(s.choices() == choices && s.summary().is_empty() && s.can_undo().is_none());
    assert!(p.state(&id).is_none() && read(&id).is_none());
    assert_eq!(session::waiting(&ws, &Progress::open(&f).unwrap(), at_day(1)), 4);
    // a later one: the state before it, to the last digit, also read back; answered again it is as if once
    s.answer(&mut p, Knew, How::Thought, at_day(1)).unwrap();
    let old = read(&id).unwrap();
    let mut s = Session::plan(&ws[..], &p, at_day(30), Pick::Early, 10);
    while s.card().unwrap().id != id {
        s.answer(&mut p, Knew, How::Thought, at_day(30)).unwrap();
    }
    s.answer(&mut p, Missed, How::Thought, at_day(30)).unwrap();
    assert_eq!(read(&id).unwrap().missed, 1);
    s.undo(&mut p).unwrap();
    assert_eq!((read(&id), p.state(&id).copied()), (Some(old), Some(old)));
    s.answer(&mut p, Knew, How::Thought, at_day(30)).unwrap();
    assert_eq!((read(&id).unwrap().answers, read(&id).unwrap().missed), (2, 0));
    // the last card: the session goes on
    while s.card().is_some() {
        s.answer(&mut p, Knew, How::Thought, at_day(30)).unwrap();
    }
    s.undo(&mut p).unwrap();
    assert!(s.card().is_some() && s.place() == (3, 4));
    // another window answered the same word since: that stays
    let mut a = Session::plan(&ws, &p, at_day(400), Pick::Early, 1);
    let id = a.card().unwrap().id.clone();
    a.answer(&mut p, Missed, How::Thought, at_day(400)).unwrap();
    let theirs = Progress::open(&f).unwrap().answer(&id, Ask::Meaning, Knew, How::Thought, at_day(400)).0;
    a.undo(&mut p).unwrap();
    assert_eq!(read(&id).unwrap().answers, theirs.answers);
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn slower_stays_until_turned_off() {
    let d = scratch("slower");
    let f = d.join("p.jsonl");
    let mut p = Progress::open(&f).unwrap();
    assert!(!p.slower());
    p.set_slower(true).unwrap();
    p.set_pick(true).unwrap();
    p.answer("ru:да", Ask::Meaning, Knew, How::Thought, at_day(1)).1.unwrap();
    let q = Progress::open(&f).unwrap();
    assert!(q.slower() && q.pick() && q.state("ru:да").is_some());
    p.set_slower(false).unwrap();
    let q = Progress::open(&f).unwrap();
    assert!(!q.slower() && q.pick());
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn due_first_but_new_words_get_a_place() {
    let d = scratch("mix");
    let mut p = Progress::open(&d.join("p.jsonl")).unwrap();
    let ws = many(30);
    for w in &ws[..20] {
        p.answer(&w.id(), Ask::Meaning, Knew, How::Thought, at_day(1)).1.unwrap();
    }
    let new = |s: &Session, p: &Progress| s.queue.iter().filter(|i| p.state(&i.card.id).is_none()).count();
    let s = Session::plan(&ws, &p, at_day(10), Pick::Due, 10);
    assert_eq!((s.place().1, new(&s, &p)), (10, 2));
    // without new ones the due words fill it; with none due, only new ones
    assert_eq!(new(&Session::plan(&ws[..20], &p, at_day(10), Pick::Due, 10), &p), 0);
    assert_eq!(new(&Session::plan(&ws, &p, at_day(1), Pick::Due, 10), &p), 10);
    // nothing due: early
    assert_eq!(Session::plan(&ws[..20], &p, at_day(1), Pick::Due, 10).place().1, 0);
    assert_eq!(Session::plan(&ws[..20], &p, at_day(1), Pick::Early, 10).place().1, 10);
    assert_eq!(session::next_in(&ws[..20], &p, at_day(1)), Some(2));
    assert_eq!(session::next_in(&[], &p, at_day(1)), None);
    std::fs::remove_dir_all(d).unwrap();
}

/// Sixty words, a year, one session a day, a learner whose memory is FSRS's own: words are asked when about 90% are
/// still known, and the days between grow.
#[test]
fn a_year_of_practice() {
    let d = scratch("year");
    let mut p = Progress::open(&d.join("p.jsonl")).unwrap();
    let ws = many(60);
    let mut rng = crate::Rng::new(7);
    let (mut asked, mut knew, mut late, mut gaps) = (0, 0, 0, 0);
    for day in 0..365 {
        let mut s = Session::plan(&ws, &p, at_day(day), Pick::Due, 10);
        while let Some(c) = s.card() {
            let st = p.state(&c.id).copied();
            let ask = s.ask();
            gaps += (ask == Ask::Gap) as u32;
            // (thinking of a word for the first time: as likely as knowing a new one)
            let st = st.filter(|s| s.ask == ask || ask == Ask::Meaning);
            let chance = st.map(|s| fsrs::recall(s.memory, day - s.last)).unwrap_or(0.5);
            let k = rng.unit() < chance;
            if st.is_some_and(|s| s.last < day) {
                asked += 1;
                knew += k as u32;
                late += (day > 300) as u32;
            }
            s.answer(&mut p, if k { Knew } else { Missed }, How::Thought, at_day(day)).unwrap();
        }
    }
    let share = knew as f64 / asked as f64;
    println!("reviews in a year {asked}, gap cards {gaps}, known {:.0}%, in the last 65 days {late}", share * 100.0);
    assert!((0.82..0.95).contains(&share), "{share}");
    assert!((late as f64 / 65.0) < 3.0, "{late}");
    std::fs::remove_dir_all(d).unwrap();
}

// ---- first the meaning, then the gap

#[test]
fn the_gap_comes_after_the_meaning_was_known_on_three_days() {
    let d = scratch("stages");
    let f = d.join("p.jsonl");
    let mut p = Progress::open(&f).unwrap();
    let ws = many(1);
    let id = ws[0].id();
    let one = |p: &mut Progress, day: i64, pick: Pick, g: Grade| {
        let mut s = Session::plan(&ws, p, at_day(day), pick, 10);
        let ask = s.ask();
        s.answer(p, g, How::Picked, at_day(day)).unwrap();
        ask
    };
    assert_eq!(one(&mut p, 10, Pick::Due, Knew), Ask::Meaning);
    // the same day over and over is one day
    for _ in 0..5 {
        assert_eq!(one(&mut p, 10, Pick::Early, Knew), Ask::Meaning);
    }
    assert_eq!(p.state(&id).unwrap().known, 1);
    // by itself, on the days it is due: after about a week
    let mut asks = Vec::new();
    for day in 11..40 {
        if p.state(&id).unwrap().due <= day {
            asks.push((day, one(&mut p, day, Pick::Due, Knew)));
        }
    }
    let first = asks.iter().find(|a| a.1 == Ask::Gap).unwrap().0;
    assert_eq!(asks.iter().filter(|a| a.1 == Ask::Meaning).count() as u32, KNOWN_DAYS - 1);
    assert!((15..=20).contains(&first), "{asks:?}");
    // it stays the gap, and the days between grow
    let due: Vec<i64> = asks.iter().filter(|a| a.1 == Ask::Gap).map(|a| a.0).collect();
    assert!(due.len() >= 2 && due.len() <= 4, "{due:?}");
    let q = *Progress::open(&f).unwrap().state(&id).unwrap();
    assert_eq!((q.ask, q.next(), q.known), (Ask::Gap, Ask::Gap, KNOWN_DAYS));
    // missed: the meaning card is back in the same session, and again until it was known on three days
    let mut s = Session::plan(&ws, &p, at_day(100), Pick::Due, 10);
    assert_eq!(s.ask(), Ask::Gap);
    s.answer(&mut p, Missed, How::Thought, at_day(100)).unwrap();
    assert_eq!((s.ask(), s.again(), p.state(&id).unwrap().known), (Ask::Meaning, true, 0));
    // (taken back: it is the gap again)
    s.undo(&mut p).unwrap();
    assert_eq!((s.ask(), *p.state(&id).unwrap()), (Ask::Gap, q));
    s.answer(&mut p, Missed, How::Thought, at_day(100)).unwrap();
    s.answer(&mut p, Knew, How::Thought, at_day(100)).unwrap();
    assert_eq!(p.state(&id).unwrap().known, 0, "a day that began with a miss is not a known day");
    for (day, ask) in [(101, Ask::Meaning), (102, Ask::Meaning), (103, Ask::Meaning), (104, Ask::Gap)] {
        assert_eq!(one(&mut p, day, Pick::Early, Knew), ask, "{day}");
    }
    // a meaning missed in between: from the start
    one(&mut p, 110, Pick::Early, Missed);
    one(&mut p, 111, Pick::Early, Knew);
    one(&mut p, 112, Pick::Early, Missed);
    assert_eq!(p.state(&id).unwrap().known, 0);
    std::fs::remove_dir_all(d).unwrap();
}

#[test]
fn answers_to_the_old_cards_do_not_count() {
    let d = scratch("old");
    let f = d.join("practice.jsonl");
    let ws = many(3);
    let old = format!("{{\"mode\":\"pick\"}}\n{{\"speed\":\"slower\"}}\n{{\"word\":\"{0}\",\"at\":1797970178,\"grade\":3,\"how\":\"pick\",\"day\":20809,\"stability\":2.30650,\"difficulty\":2.11810,\"due\":20811,\"answers\":1,\"missed\":0}}\n{{\"word\":\"{0}\",\"undo\":true,\"day\":20809,\"stability\":2.3,\"difficulty\":2.1,\"due\":20811,\"answers\":1,\"missed\":0}}\n", ws[0].id());
    std::fs::write(&f, &old).unwrap();
    let mut p = Progress::open(&f).unwrap();
    assert!(p.state(&ws[0].id()).is_none() && p.pick() && p.slower());
    assert_eq!(session::waiting(&ws, &p, at_day(20809)), 3);
    // the copy is the file as it was; the file itself keeps every line
    assert_eq!(p.old_copy(), d.join("practice-old.jsonl"));
    assert_eq!(std::fs::read_to_string(p.old_copy()).unwrap(), old);
    p.answer(&ws[0].id(), Ask::Meaning, Knew, How::Picked, at_day(20810)).1.unwrap();
    assert!(std::fs::read_to_string(&f).unwrap().starts_with(&old));
    // opened again: the new answer counts, the copy stays what it was
    let p = Progress::open(&f).unwrap();
    assert_eq!((p.state(&ws[0].id()).unwrap().answers, p.state(&ws[0].id()).unwrap().known), (1, 1));
    assert_eq!(std::fs::read_to_string(p.old_copy()).unwrap(), old);
    // a file without old answers gets no copy
    let g = d.join("fresh.jsonl");
    let mut p = Progress::open(&g).unwrap();
    p.answer("ru:да", Ask::Meaning, Knew, How::Picked, at_day(1)).1.unwrap();
    Progress::open(&g).unwrap();
    assert!(!d.join("fresh-old.jsonl").exists());
    std::fs::remove_dir_all(d).unwrap();
}

// ---- the four meanings

fn saved(lemma: &str, kind: &str, meaning: &str, lang: &str, line: &str, tr: &str) -> SavedWord {
    SavedWord { word: lemma.into(), lemma: lemma.into(), shown: lemma.into(), lang: "ru".into(), kind: kind.into(), meaning: meaning.into(), meaning_lang: lang.into(), line: line.into(), line_tr: tr.into(), ..Default::default() }
}
fn right_of(w: &SavedWord, all: &[SavedWord]) -> String {
    let (m, r) = Card::new(w).unwrap().meanings(w, all, 1).unwrap();
    m[r].clone()
}

#[test]
fn the_meaning_is_the_one_of_its_line() {
    let long = "to experience, to go through; to endure, to suffer, to ache; to be upset, to worry";
    assert_eq!(right_of(&saved("переживать", "verb, imperfective", long, "en", "Я переживать.", "I was worried about you."), &[]), "to worry, to be upset");
    assert_eq!(right_of(&saved("бардак", "noun, masculine", "brothel; disorder, jumble, clutter, mess", "en", "Бардак.", "It got messed up again."), &[]), "mess, disorder");
    // nothing of it in the translation: a word of each of the first two senses
    assert_eq!(right_of(&saved("съехать", "verb, perfective", "to go down, to slide down; to move (from a place of residence)", "en", "Съехать.", "If you want me out"), &[]), "to go down, to move");
    // brackets (also in brackets), Russian and doubles out
    assert_eq!(right_of(&saved("ноша", "noun", "load, burden (verbal noun of нести́ (nestí) (x))", "en", "", ""), &[]), "load, burden");
    assert_eq!(right_of(&saved("мнение", "noun", "opinion (person's); opinion (official statement)", "en", "", ""), &[]), "opinion");
    assert_eq!(right_of(&saved("работать", "verb", "werken; functioneren", "nl", "Он работать.", "Hij heeft gewerkt."), &[]), "werken");
    // saved without a meaning: only the line to think about
    let w = saved("дом", "noun", "", "en", "Это дом.", "This is a house.");
    assert!(Card::new(&w).unwrap().meanings(&w, &[], 1).is_none());
}

#[test]
fn wrong_meanings_are_the_same_kind_and_something_else() {
    let all = vec![
        saved("квартира", "noun, feminine", "apartment, flat; quarters", "en", "Вот квартира.", "Here is the apartment."),
        saved("дом", "noun, masculine", "house, home", "en", "", ""),
        saved("жильё", "noun, neuter", "dwelling, flat", "en", "", ""),
        saved("мнение", "noun, neuter", "opinion", "en", "", ""),
        saved("ложка", "noun, feminine", "spoon", "en", "", ""),
        saved("вилка", "noun, feminine", "fork", "en", "", ""),
        saved("говорить", "verb, imperfective", "to speak", "en", "", ""),
        saved("собака", "noun, feminine", "hond", "nl", "", ""),
        saved("зелёный", "adjective", "groen", "nl", "", ""),
        saved("под", "preposition", "under, beneath", "en", "", ""),
    ];
    let mut own = 0;
    let mut places = [0; 4];
    for seed in 0..400 {
        for w in &all {
            let (m, r) = Card::new(w).unwrap().meanings(w, &all, seed).unwrap();
            let mut k = m.clone();
            k.sort();
            k.dedup();
            assert_eq!((m.len(), k.len()), (4, 4), "{m:?}");
            if w.lemma == "квартира" {
                places[r] += 1;
                assert_eq!(m[r], "apartment, flat");
                // no home and no other flat; nouns; in English
                assert!(!m.iter().enumerate().any(|(i, x)| i != r && ["house", "home", "flat", "dwelling", "hond"].iter().any(|b| x.contains(b)) || x.starts_with("to ")), "{m:?}");
                let n = m.iter().filter(|x| ["opinion", "spoon", "fork"].contains(&x.as_str())).count();
                assert!(n <= 2, "{m:?}");
                own += n;
            }
            if w.lemma == "говорить" {
                assert!(m.iter().all(|x| x.starts_with("to ")), "{m:?}");
            }
            if w.lemma == "под" {
                assert!(!m.iter().enumerate().any(|(i, x)| i != r && x.contains("under")), "{m:?}");
            }
        }
    }
    assert!(own > 600, "the other saved words are used: {own}");
    assert!(places.iter().all(|p| *p > 50), "{places:?}");
    // the same card has the same four in the same places
    let c = Card::new(&all[0]).unwrap();
    assert_eq!(c.meanings(&all[0], &all, 7), c.meanings(&all[0], &all, 7));
}

#[test]
fn the_built_in_meanings_are_sound() {
    let mut n = std::collections::HashMap::new();
    for l in include_str!("glosses.txt").lines().filter(|l| !l.starts_with('#')) {
        let f: Vec<&str> = l.split('|').collect();
        assert_eq!(f.len(), 5, "{l}");
        assert!(f[1].split(", ").count() == 2 && f[2].split(", ").count() == 2, "{l}");
        assert!(f[0] != "verb" || f[1].split(", ").all(|p| p.starts_with("to ")), "{l}");
        *n.entry(f[0]).or_insert(0) += 1;
    }
    assert!(n.values().all(|n| *n >= 7) && n.len() == 10, "{n:?}");
}

// ---- moved videos

#[test]
fn renamed_and_moved_videos_are_found_by_name() {
    let d = scratch("moved");
    let s2 = d.join("Dexter").join("Season 2");
    std::fs::create_dir_all(&s2).unwrap();
    for f in ["Dexter - S02E01 - It's Alive!.mp4", "Dexter - S02E01 - It's Alive!.srt", "Dexter - S02E10 - Harry.mp4", "Other - S02E01.mp4", "clip.mp4"] {
        std::fs::write(s2.join(f), "").unwrap();
    }
    let names = |p: std::path::PathBuf| moved::candidates(&p).into_iter().map(|(p, same)| (p.file_name().unwrap().to_string_lossy().to_string(), same)).collect::<Vec<_>>();
    assert_eq!(names(s2.join("Dexter.S02E01.mp4")), [("Dexter - S02E01 - It's Alive!.mp4".to_string(), false)]);
    assert_eq!(names(d.join("Dexter").join("clip.mp4")), [("clip.mp4".to_string(), true)]);
    assert!(names(s2.join("Dexter.S03E01.mp4")).is_empty());
    assert!(names("Q:\\gone\\x.mp4".into()).is_empty());
    assert!(moved::same_line("Перед тем, как мы\nтебя забрали?", "Перед тем как мы тебя забрали"));
    assert!(!moved::same_line("Нет.", "Нет, спасибо."));
    std::fs::remove_dir_all(d).unwrap();
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
#[test]
fn f2_an_answer_that_failed_is_written_later() {
    use std::os::windows::fs::OpenOptionsExt;
    let d = std::env::temp_dir().join("fv-review2").join(format!("f2-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let f = d.join("practice.jsonl");
    let mut p = Progress::open(&f).unwrap();
    p.answer("ru:a", Ask::Meaning, Knew, How::Thought, at_day(100)).1.unwrap();
    let hold = std::fs::OpenOptions::new().read(true).share_mode(1).open(&f).unwrap(); // others may only read
    let failed = p.answer("ru:b", Ask::Meaning, Knew, How::Thought, at_day(100)).1.is_err();
    drop(hold);
    p.answer("ru:c", Ask::Meaning, Knew, How::Thought, at_day(100)).1.unwrap();
    println!("the locked answer said it failed: {failed}");
    let again = Progress::open(&f).unwrap();
    assert!(again.state("ru:a").is_some() && again.state("ru:c").is_some());
    assert!(again.state("ru:b").is_some(), "the answer given during the lock is lost");
}
#[test]
fn f7_a_word_from_a_wrong_clock_comes_back() {
    let d = std::env::temp_dir().join("fv-review2").join(format!("f7-{}", std::process::id()));
    std::fs::create_dir_all(&d).unwrap();
    let mut p = Progress::open(&d.join("practice.jsonl")).unwrap();
    let w = word("говорить", "говорить", "говори́ть", "to speak", "Я хочу говорить это.");
    p.answer(&w.id(), Ask::Meaning, Knew, How::Thought, at_day(2000)).1.unwrap();
    assert_eq!(session::waiting(&[w], &p, at_day(100)), 1, "the word stays away for 1900 days");
}

