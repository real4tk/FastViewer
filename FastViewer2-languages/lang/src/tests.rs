// The catalog's checks and the formats. Only `generation_moves` touches the language in use; every other test
// names its language (the *_in functions), so tests running side by side never see each other's language.
use crate::catalog::{Forms, catalog};
use crate::fmt::{self, Civil};
use crate::message::message_in;
use crate::*;

fn forms_of(f: &Forms) -> [Option<&'static str>; 4] {
    [f.one, f.few, f.many, f.other]
}

fn is_plural(e: &crate::catalog::Entry) -> bool {
    Lang::ALL.iter().any(|&l| {
        let f = e.get(l);
        f.few.is_some() || f.many.is_some() || f.other.is_some()
    })
}

#[test]
fn catalog_reads_without_problems() {
    let c = catalog();
    assert!(c.problems.is_empty(), "catalog problems:\n{}", c.problems.join("\n"));
    assert!(c.entries.len() > 1000, "only {} entries", c.entries.len());
}

#[test]
fn every_entry_has_all_three_languages_and_its_plural_forms() {
    let mut bad = Vec::new();
    for e in &catalog().entries {
        if is_plural(e) {
            for l in [Lang::En, Lang::Nl] {
                let f = e.get(l);
                if f.one.is_none() || f.other.is_none() || f.few.is_some() || f.many.is_some() {
                    bad.push(format!("{} {}: needs exactly one + other", e.key, l.code()));
                }
            }
            let f = e.get(Lang::Ru);
            if f.one.is_none() || f.few.is_none() || f.many.is_none() || f.other.is_some() {
                bad.push(format!("{} ru: needs one + few + many", e.key));
            }
        } else {
            for l in Lang::ALL {
                if e.get(l).one.is_none() {
                    bad.push(format!("{} {}: missing", e.key, l.code()));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn placeholders_are_the_same_in_every_language() {
    let mut bad = Vec::new();
    for e in &catalog().entries {
        // (a format names the parts it uses: Russian's short date takes {dd}.{mm}, English {m}/{d})
        if e.kind == "fmt" && e.key.starts_with("fmt.") {
            continue;
        }
        let en: Vec<&str> = forms_of(e.get(Lang::En)).into_iter().flatten().collect();
        let mut want: Vec<&str> = placeholders(en[0]).into_iter().collect();
        want.sort();
        want.dedup();
        for l in Lang::ALL {
            for t in forms_of(e.get(l)).into_iter().flatten() {
                let mut got: Vec<&str> = placeholders(t);
                got.sort();
                got.dedup();
                if got != want {
                    bad.push(format!("{} {}: {:?} vs English {:?}: {t}", e.key, l.code(), got, want));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn texts_are_clean() {
    let mut bad = Vec::new();
    for e in &catalog().entries {
        let en = e.get(Lang::En).one.unwrap_or("");
        let en_lead = en.len() - en.trim_start().len();
        for l in Lang::ALL {
            for t in forms_of(e.get(l)).into_iter().flatten() {
                if t.is_empty() {
                    bad.push(format!("{} {}: empty", e.key, l.code()));
                }
                if t.contains(['\t', '\n', '\r']) || t.ends_with(' ') {
                    bad.push(format!("{} {}: tab, line break or trailing space", e.key, l.code()));
                }
                if t.len() - t.trim_start().len() != en_lead {
                    bad.push(format!("{} {}: leading spaces differ from English", e.key, l.code()));
                }
                if l == Lang::Ru && t.contains(['ё', 'Ё']) {
                    bad.push(format!("{} ru: ё (Microsoft's Russian writes е)", e.key));
                }
                // a long text that is cut keeps its "…"; a text that asks for more keeps its "..."
                let ends = |s: &str| s.ends_with("...") || s.ends_with('…');
                if ends(en) != ends(t) && e.kind != "fmt" {
                    bad.push(format!("{} {}: \"...\" at the end differs from English", e.key, l.code()));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn keys_and_kinds_are_known() {
    const KINDS: &[&str] = &[
        "menu", "menuh", "dd", "btn", "btn96", "cardbtn", "dlgbtn", "dlgtitle", "rail", "title", "sub", "row", "desc",
        "words", "label", "strong", "tip", "toast", "card", "dialog", "name", "info", "key", "win", "msg", "msgpart",
        "unit", "fmt", "month", "gram", "bar", "trimbar", "trimhint", "cropbar", "gridbtn",
    ];
    let mut bad = Vec::new();
    for e in &catalog().entries {
        let k = e.kind;
        let ok = KINDS.contains(&k) || k.starts_with("seg=") || k.strip_prefix("fixed=").is_some_and(|n| n.parse::<u32>().is_ok());
        if !ok {
            bad.push(format!("{}: unknown kind {k}", e.key));
        }
        if !e.key.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_') || e.key.starts_with('.') || e.key.ends_with('.') {
            bad.push(format!("{}: a key is letters, digits and dots", e.key));
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn lookups_fall_back() {
    assert_eq!(t_in(Lang::Ru, "set.language"), "Язык");
    assert_eq!(t_in(Lang::Nl, "set.language"), "Taal");
    assert_eq!(t_in(Lang::En, "no.such.key"), "no.such.key");
    assert_eq!(tf_in(Lang::Nl, "trim.replaceTitle", &[("name", "a.mp4")]), "a.mp4 vervangen?");
}

#[test]
fn plural_forms_follow_cldr() {
    use Plural::*;
    let ru = |n| plural_form(Lang::Ru, n);
    assert_eq!([ru(0), ru(1), ru(2), ru(4), ru(5), ru(11), ru(12), ru(14), ru(21), ru(22), ru(25), ru(101), ru(111), ru(112), ru(1000)], [Many, One, Few, Few, Many, Many, Many, Many, One, Few, Many, One, Many, Many, Many]);
    assert_eq!([plural_form(Lang::Nl, 0), plural_form(Lang::Nl, 1), plural_form(Lang::Nl, 2)], [Other, One, Other]);
    assert_eq!(plural_form(Lang::En, 21), Other);
    assert_eq!(tn_in(Lang::Ru, "grid.items", 1, &[]), "1 файл");
    assert_eq!(tn_in(Lang::Ru, "grid.items", 2, &[]), "2 файла");
    assert_eq!(tn_in(Lang::Ru, "grid.items", 5, &[]), "5 файлов");
    assert_eq!(tn_in(Lang::Ru, "grid.items", 21, &[]), "21 файл");
    assert_eq!(tn_in(Lang::Ru, "grid.items", 1234, &[]), "1\u{00A0}234 файла");
    assert_eq!(tn_in(Lang::Nl, "grid.items", 1, &[]), "1 bestand");
    assert_eq!(tn_in(Lang::Nl, "grid.items", 2000, &[]), "2.000 bestanden");
    assert_eq!(tn_in(Lang::En, "grid.items", 1, &[]), "1 item");
    assert_eq!(tn_in(Lang::En, "grid.items", 1234, &[]), "1,234 items");
    assert_eq!(tn_in(Lang::Ru, "grid.matches", 21, &[("total", "40"), ("query", "x")]), "21 из 40 содержит «x»");
    assert_eq!(tn_in(Lang::Nl, "grid.matches", 1, &[("total", "40"), ("query", "x")]), "1 van 40 bevat “x”");
}

#[test]
fn numbers_and_sizes() {
    assert_eq!(fmt::dec_in(Lang::En, 1234.5, 1), "1,234.5");
    assert_eq!(fmt::dec_in(Lang::Nl, 1234.5, 1), "1.234,5");
    assert_eq!(fmt::dec_in(Lang::Ru, 1234.5, 1), "1\u{00A0}234,5");
    assert_eq!(fmt::dec_in(Lang::Ru, -0.04, 1), "0,0");
    assert_eq!(fmt::int_in(Lang::En, 999), "999");
    assert_eq!(fmt::int_in(Lang::Ru, -12345), "-12\u{00A0}345");
    assert_eq!(fmt::size_in(Lang::Nl, 1_500_000), "1,5\u{00A0}MB");
    assert_eq!(fmt::size_in(Lang::Nl, 51_200), "51\u{00A0}kB");
    assert_eq!(fmt::size_in(Lang::Ru, 4_100_000_000), "4,1\u{00A0}ГБ");
    assert_eq!(fmt::size_in(Lang::Ru, 3), "3\u{00A0}байта");
    assert_eq!(fmt::size_in(Lang::Ru, 5), "5\u{00A0}байт");
    assert_eq!(fmt::percent_in(Lang::Ru, 45.0), "45\u{00A0}%");
    assert_eq!(fmt::percent_in(Lang::Nl, 45.0), "45%");
    assert_eq!(fmt::speed_in(Lang::Ru, 1.5), "1,5×");
    assert_eq!(fmt::secs_in(Lang::Ru, 12.34), "12,3\u{00A0}с");
    assert_eq!(fmt::fps_in(Lang::Ru, 29.97), "30\u{00A0}кадр/с");
    assert_eq!(fmt::size_1024_in(Lang::Ru, 3 * 1024 * 1024 / 2), "1,5\u{00A0}МБ");
    assert_eq!(fmt::clock(3725.0), "1:02:05");
    assert_eq!(fmt::dec_in(Lang::En, 1e19, 0), "10,000,000,000,000,000,000");
    assert_eq!(fmt::time_in(Lang::Ru, Civil::new(2026, 1, 1, 24, 61)), "23:59");
}

/// English is what 2.0 writes today, character for character (human_size, secs_text, speed_label, mb_text,
/// size_words), so switching to fvlang changes nothing for English.
#[test]
fn english_is_what_2_0_writes_today() {
    fn human_size(b: u64) -> String {
        let b = b as f64;
        if b >= 1e9 {
            format!("{:.1}\u{00A0}GB", b / 1e9)
        } else if b >= 1e6 {
            format!("{:.1}\u{00A0}MB", b / 1e6)
        } else if b >= 1e3 {
            format!("{:.0}\u{00A0}KB", b / 1e3)
        } else {
            format!("{b:.0}\u{00A0}bytes")
        }
    }
    fn size_words(bytes: u64) -> String {
        if bytes >= 10 * 1024 * 1024 {
            format!("{}\u{00A0}MB", bytes.div_ceil(1024 * 1024))
        } else if bytes >= 1024 * 1024 {
            format!("{:.1}\u{00A0}MB", bytes as f64 / (1024.0 * 1024.0))
        } else {
            format!("{}\u{00A0}KB", bytes.div_ceil(1024).max(1))
        }
    }
    for b in [0u64, 2, 999, 1000, 1499, 51_200, 999_499, 1_000_000, 1_549_999, 99_999_999, 999_949_999, 1_000_000_000, 12_345_678_901] {
        assert_eq!(fmt::size_in(Lang::En, b), human_size(b), "size {b}");
    }
    // where 2.0 picks the unit before rounding, fvlang doesn't: "1000\u{00A0}KB" -> "1.0\u{00A0}MB", "1000.0\u{00A0}MB" -> "1.0\u{00A0}GB"
    assert_eq!(fmt::size_in(Lang::En, 999_999), "1.0\u{00A0}MB");
    assert_eq!(fmt::size_in(Lang::En, 999_999_999), "1.0\u{00A0}GB");
    for b in [1u64, 1023, 1024, 1025, 1024 * 1024, 1024 * 1024 * 1024 * 3, 3 * 1024 * 1024 / 2, 10 * 1024 * 1024 - 1, 10 * 1024 * 1024, 123_456_789] {
        assert_eq!(fmt::size_1024_in(Lang::En, b), size_words(b), "size_words {b}");
    }
    for s in [0.0, 0.04, 4.0, 12.34, 59.96] {
        assert_eq!(fmt::secs_in(Lang::En, s), format!("{s:.1}\u{00A0}s"));
    }
    for x in [0.25, 0.5, 1.0, 1.25, 1.5, 2.0, 4.0] {
        let t = format!("{x}");
        assert_eq!(fmt::speed_in(Lang::En, x), format!("{}×", t.trim_end_matches(".0")));
    }
    for mb in [0.5, 9.94, 10.0, 48.6] {
        let want = if mb < 10.0 { format!("{mb:.1}\u{00A0}MB") } else { format!("{mb:.0}\u{00A0}MB") };
        assert_eq!(fmt::mb_in(Lang::En, mb), want);
    }
    assert_eq!(fmt::mb_in(Lang::En, 9.96), "10\u{00A0}MB", "2.0 writes 10.0 MB here");
    assert_eq!(fmt::percent_in(Lang::En, 45.4), "45%");
}

#[test]
fn dates_and_times() {
    let c = Civil::new(2026, 12, 4, 14, 5);
    assert_eq!(fmt::date_in(Lang::En, c), "Dec 4, 2026");
    assert_eq!(fmt::date_in(Lang::Nl, c), "4 dec. 2026");
    assert_eq!(fmt::date_in(Lang::Ru, c), "4 дек. 2026 г.");
    assert_eq!(fmt::date_short_in(Lang::En, c), "12/4/2026");
    assert_eq!(fmt::date_short_in(Lang::Nl, c), "4-12-2026");
    assert_eq!(fmt::date_short_in(Lang::Ru, c), "04.12.2026");
    assert_eq!(fmt::time_in(Lang::En, c), "14:05");
    assert_eq!(fmt::time_in(Lang::En, Civil::new(2026, 1, 1, 0, 7)), "0:07");
    assert_eq!(fmt::time_in(Lang::Ru, c), "14:05");
    assert_eq!(fmt::date_time_in(Lang::Nl, c), "4 dec. 2026 14:05");
    assert_eq!(fmt::date_time_in(Lang::Ru, c), "4 дек. 2026 г., 14:05");
    let n = Civil::new(2026, 11, 30, 9, 0);
    assert_eq!(fmt::day_time_in(Lang::En, n), "Nov 30 at 9:00");
    assert_eq!(fmt::day_time_in(Lang::Nl, n), "30 nov. om 9:00");
    assert_eq!(fmt::day_time_in(Lang::Ru, n), "30 нояб. в 9:00");
    // every month has its name in every language
    for l in Lang::ALL {
        for m in 1..=12 {
            assert!(!fmt::date_in(l, Civil::new(2026, m, 1, 0, 0)).contains("month."));
        }
    }
}

/// Every msg entry is found again from its English, in Dutch and Russian.
#[test]
fn messages_turn_back() {
    let mut bad = Vec::new();
    for e in &catalog().entries {
        if e.kind != "msg" {
            continue;
        }
        for (form, n) in [(e.get(Lang::En).one, 1i64), (e.get(Lang::En).other, 7)] {
            let Some(en) = form else { continue };
            // sample values: "n" is a count, the rest plain words nothing else matches
            let names = placeholders(en);
            let vals: Vec<(String, String)> = names.iter().enumerate().map(|(i, &p)| (p.to_string(), if p == "n" { n.to_string() } else { format!("Zq{i}") })).collect();
            let args: Vec<(&str, &str)> = vals.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
            let english = fill(en, &args).into_owned();
            for l in [Lang::Nl, Lang::Ru] {
                let want = tn_in(l, e.key, n, &args);
                let got = message_in(l, &english);
                if got != want {
                    bad.push(format!("{} {}: {english:?} -> {got:?}, want {want:?}", e.key, l.code()));
                }
            }
        }
    }
    assert!(bad.is_empty(), "{}", bad.join("\n"));
}

#[test]
fn messages_from_the_crates() {
    // engine: "What: why" from plain_io / plain_open (the [detail] is cut off before)
    assert_eq!(message_in(Lang::Nl, "The original can't be read: the disk is full"), "Het origineel kan niet worden gelezen: de schijf is vol");
    // captions: a reason lower-cased and without its full stop
    assert_eq!(
        message_in(Lang::Ru, "Couldn't make captions: this file has no sound, or Windows can't decode it."),
        "Не удалось создать субтитры: в этом файле нет звука, или Windows не может его декодировать."
    );
    assert_eq!(message_in(Lang::Ru, "Captions ready (3 lines). Saved for next time."), "Субтитры готовы и сохранены (3 строки).");
    assert_eq!(message_in(Lang::Ru, "Captions ready (25 lines). Saved for next time."), "Субтитры готовы и сохранены (25 строк).");
    // system: a size and a day inside a sentence
    assert_eq!(
        message_in(Lang::Ru, "The update needs 1.5 MB more free space on C:\\. Free up some space and try again."),
        "На диске C:\\ недостаточно места для обновления (нужно еще 1,5\u{00A0}МБ). Освободите место и повторите попытку."
    );
    assert_eq!(message_in(Lang::Nl, "2 errors in the last 30 days, the last on 30 Nov at 14:05."), "2 fouten in de afgelopen 30 dagen, de laatste op 30 nov. om 14:05.");
    assert_eq!(message_in(Lang::Ru, "1 error in the last 30 days, the last on 3 Jan at 09:30."), "1 ошибка за последние 30 дней, последняя — 3 янв. в 9:30.");
    assert_eq!(
        message_in(Lang::Nl, "FastViewer was removed from Open with and Default apps. Windows will ask which app to use the next time you open .jpg, .png and .mp4 files."),
        "FastViewer is verwijderd uit Openen met en Standaard-apps. Windows vraagt welke app je wilt gebruiken als je weer .jpg, .png en .mp4-bestanden opent."
    );
    // a version is never written as a number
    assert_eq!(message_in(Lang::Ru, "The new version didn't start on this PC, so you still have version 2.0.1."), "Новая версия не запустилась на этом компьютере, поэтому осталась версия 2.0.1.");
    // unknown: unchanged; English: unchanged; a part pattern never matches a whole unknown sentence
    assert_eq!(message_in(Lang::Ru, "Something new and strange"), "Something new and strange");
    assert_eq!(message_in(Lang::En, "The original can't be read"), "The original can't be read");
    assert_eq!(message_in(Lang::Nl, "Cats and dogs"), "Cats and dogs");
    assert_eq!(message_in(Lang::Ru, "Making it fit in 10 MB"), "Уменьшение до 10 МБ");
    // free text inside a sentence stays as it is; only reasons, steps and lists are turned
    assert_eq!(message_in(Lang::Ru, "Couldn't save the new video (rock and roll)."), "Не удалось сохранить новое видео (rock and roll).");
    assert_eq!(message_in(Lang::Ru, "Couldn't save the new video (Sound)."), "Не удалось сохранить новое видео (Sound).");
    // an unknown first half: the whole sentence stays English
    assert_eq!(message_in(Lang::Ru, "Some unknown thing: Cancelled."), "Some unknown thing: Cancelled.");
    // a decimal count: Russian's few form
    assert_eq!(message_in(Lang::Ru, "Captions ready (1.5 lines). Saved for next time."), "Субтитры готовы и сохранены (1,5 строки).");
    // the Dutch failure sentence reads right
    assert_eq!(message_in(Lang::Nl, "Couldn't translate: the translation stopped."), "Kan niet vertalen: the translation stopped.");
    assert_eq!(lower_first("GIF maken"), "GIF maken");
    assert_eq!(lower_first("Bestand schrijven"), "bestand schrijven");
}

#[test]
fn choice_round_trips() {
    for c in [Choice::Windows, Choice::Fixed(Lang::En), Choice::Fixed(Lang::Nl), Choice::Fixed(Lang::Ru)] {
        assert_eq!(Choice::parse(c.value()), c);
        assert_eq!(Choice::from_index(c.index()), c);
    }
    assert_eq!(Choice::parse(""), Choice::Windows);
    assert_eq!(Choice::parse("de"), Choice::Windows);
    assert_eq!(Choice::parse("NL"), Choice::Fixed(Lang::Nl));
    assert_eq!(Choice::from_index(9), Choice::Windows);
    assert_eq!(crate::windows::from_langid(0x0413), Lang::Nl);
    assert_eq!(crate::windows::from_langid(0x0813), Lang::Nl);
    assert_eq!(crate::windows::from_langid(0x0419), Lang::Ru);
    assert_eq!(crate::windows::from_langid(0x0809), Lang::En);
    assert_eq!(crate::windows::from_langid(0x0407), Lang::En);
}

#[test]
fn generation_moves() {
    let g = generation();
    let was = lang();
    let other = if was == Lang::Ru { Lang::Nl } else { Lang::Ru };
    set_lang(other);
    assert_eq!(lang(), other);
    assert!(generation() != g);
    let g2 = generation();
    set_lang(other);
    assert_eq!(generation(), g2, "the same language again changes nothing");
    set_lang(was);
}

#[test]
fn fill_and_search_words() {
    assert_eq!(fill("{a} of {b}", &[("a", "1"), ("b", "2")]), "1 of 2");
    assert_eq!(fill("{a} {x}", &[("a", "1")]), "1 {x}");
    assert_eq!(fill("no braces", &[("a", "1")]), "no braces");
    assert_eq!(placeholders("{name} ({i} of {n})"), vec!["name", "i", "n"]);
    let w = t_in(Lang::En, "set.language.words");
    assert!(w.contains("язык") && w.contains("taal"));
}

#[test]
fn tr_finds_by_english() {
    assert_eq!(crate::tr_in(Lang::Nl, "Open"), crate::t_in(Lang::Nl, "bar.open"));
    assert_eq!(crate::tr_in(Lang::Ru, "Something no catalog has"), "Something no catalog has");
    assert_eq!(crate::tr_in(Lang::En, "Open"), "Open");
    // a menu item and a toast with the same English: the menu item's words
    assert_eq!(tr_in(Lang::Ru, "Set as desktop background"), "Сделать фоном рабочего стола");
    // words that mean two things: each table names its keys
    assert_eq!(crate::tr_from_in(Lang::Ru, &["weight."], "Normal"), crate::t_in(Lang::Ru, "weight.normal"));
    assert_eq!(crate::tr_from_in(Lang::Ru, &["speed."], "Normal"), crate::t_in(Lang::Ru, "speed.normal"));
    assert_eq!(crate::tr_from_in(Lang::Ru, &["sort."], "Name"), crate::t_in(Lang::Ru, "sort.name"));
    assert_eq!(crate::tr_from_in(Lang::Ru, &["sort.*Short"], "Name"), crate::t_in(Lang::Ru, "sort.nameShort"));
    assert_eq!(crate::tr_from_in(Lang::Ru, &["sort."], "Folder order"), crate::t_in(Lang::Ru, "sort.folder"));
    assert_eq!(crate::tr_from_in(Lang::Ru, &["grid."], "Small"), crate::t_in(Lang::Ru, "grid.small"));
    assert_eq!(crate::tr_from_in(Lang::Ru, &["weight.", "custom.likeLook"], "Default"), crate::t_in(Lang::Ru, "custom.likeLook"));
    assert_eq!(crate::tr_from_in(Lang::Ru, &["menu.", "item."], "Delete"), crate::t_in(Lang::Ru, "btn.delete"));
    assert_eq!(crate::tr_in(Lang::Ru, "Delete"), crate::t_in(Lang::Ru, "btn.delete"));
}

#[test]
fn english_of_goes_back() {
    let nl = crate::t_in(Lang::Nl, "set.darkLight");
    assert_eq!(crate::english_of_in(Lang::Nl, nl), "Dark or light");
    assert_eq!(crate::english_of_in(Lang::Ru, "holiday.mp4"), "holiday.mp4");
}

// ======================== Tests from the second code review (27 Dec 2026) ========================
// S8-ui, P4. WHERE: append to the end of FastViewer2-languages\lang\src\tests.rs (crate fvlang).
// RUN: proof/build.sh FastViewer2-languages/lang s8_p4      Needs a PC in a time zone with summer time (the Netherlands).

/// P4: a file's time in summer and in winter, as Explorer shows it (that date's own offset, not today's).
#[test]
fn s8_p4_file_times_use_the_dates_own_offset() {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn SystemTimeToTzSpecificLocalTime(tz: *const u8, utc: *const [u16; 8], local: *mut [u16; 8]) -> i32;
    }
    let mut hours = Vec::new();
    // 15 January and 15 July 2026, 12:00 UTC
    for (secs, month) in [(1_768_478_400u64, 1u16), (1_784_116_800, 7)] {
        let utc: [u16; 8] = [2026, month, 0, 15, 12, 0, 0, 0];
        let mut local = [0u16; 8];
        assert!(unsafe { SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut local) } != 0);
        let got = crate::windows::local_civil(std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs)).unwrap();
        println!("month {month}: Windows says {}:00, FastViewer {}:00", local[4], got.h);
        hours.push((local[4] as u8, got.h));
    }
    if hours[0].0 == hours[1].0 {
        println!("no summer time in this time zone: nothing tested");
        return;
    }
    assert!(hours.iter().all(|(w, g)| w == g), "(Windows, FastViewer): {hours:?}");
}
